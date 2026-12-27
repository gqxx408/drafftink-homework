//! P0 身份收敛：hub-api 双通道鉴权集成测试。
//!
//! 测试内自造 RSA 密钥环 + 本地回环 JWKS 端点 + 用 jsonwebtoken 直签
//! `contracts::AccessClaims`（与 drafftink-id 签发端同形状），验证：
//! - id token（RS256）主通道：验签、受众绑定、过期、角色映射；
//! - HS256 存量 token 的回退通道在 id 模式下仍然可用（迁移期双通道）。
//!
//! 绝不引入 drafftink-id 服务端本体——其 axum 0.8 与中枢 axum 0.7 冲突。

mod common;

use std::sync::Arc;

use axum::routing::get;
use axum::Router;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use drafftink_contracts::{AccessClaims, ActorRole, Scope};
use drafftink_id_client::JwksVerifier;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use rsa::{
    pkcs8::{EncodePrivateKey, LineEnding},
    traits::PublicKeyParts,
    RsaPrivateKey,
};
use serde_json::json;

struct IdFixture {
    pem: String,
    jwks_url: String,
}

/// 全测试共享：一把 RSA 密钥 + 一个内存 JWKS 服务（随机端口，进程内复用）。
static FIXTURE: tokio::sync::OnceCell<IdFixture> = tokio::sync::OnceCell::const_new();

async fn fixture() -> &'static IdFixture {
    FIXTURE
        .get_or_init(|| async {
            let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).expect("rsa key");
            let pem = key
                .to_pkcs8_pem(LineEnding::LF)
                .expect("pkcs8 pem")
                .to_string();
            let jwks = json!({
                "keys": [{
                    "kty": "RSA",
                    "kid": "k1",
                    "alg": "RS256",
                    "use": "sig",
                    "n": URL_SAFE_NO_PAD.encode(key.n().to_bytes_be()),
                    "e": URL_SAFE_NO_PAD.encode(key.e().to_bytes_be()),
                }]
            });
            let app = Router::new().route(
                "/.well-known/jwks.json",
                get(move || {
                    let body = jwks.clone();
                    async move { axum::Json(body) }
                }),
            );
            // 关键：监听器必须是**纯标准库**绑定（不挂任何 tokio runtime），再在专属
            // 线程的自有 runtime 里 from_std 接管。若在调用方测试 runtime 里 bind，fd
            // 会注册到那个 runtime 的 IO 驱动——宿主测试一结束注册即失效，serve 陷入
            // accept 报错死循环且不再处理请求，其余测试回连 JWKS 会挂死到超时。
            let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind jwks");
            let addr = std_listener.local_addr().expect("jwks addr");
            std_listener
                .set_nonblocking(true)
                .expect("nonblocking jwks");
            std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("jwks runtime");
                rt.block_on(async move {
                    let listener =
                        tokio::net::TcpListener::from_std(std_listener).expect("from_std jwks");
                    axum::serve(listener, app).await.expect("serve jwks");
                });
            });
            IdFixture {
                pem,
                jwks_url: format!("http://{addr}/.well-known/jwks.json"),
            }
        })
        .await
}

/// 与 drafftink-id 签发端同口径：RS256 + kid + AccessClaims（camelCase JSON）。
fn sign_id_token(fx: &IdFixture, claims: &AccessClaims) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("k1".to_string());
    let key = EncodingKey::from_rsa_pem(fx.pem.as_bytes()).expect("rsa pem key");
    encode(&header, claims, &key).expect("encode id token")
}

fn claims_for(sub: &str, role: ActorRole) -> AccessClaims {
    let now = chrono::Utc::now().timestamp();
    AccessClaims {
        sub: sub.to_string(),
        aud: "homework".to_string(),
        iss: "drafftink-id".to_string(),
        exp: now + 900,
        iat: now,
        role,
        scope: Scope {
            school_id: "sch-1".to_string(),
            class_ids: vec!["class-A".to_string()],
            subject_ids: vec![],
            student_id: None,
        },
    }
}

fn verifier(url: &str) -> Arc<JwksVerifier> {
    Arc::new(JwksVerifier::new(url, "drafftink-id", "homework"))
}

async fn app_with_id() -> common::TestApp {
    let fx = fixture().await;
    common::test_app_with_id_auth(Some(verifier(&fx.jwks_url))).await
}

/// 有效 id token（teacher）→ 200，且数据域来自 scope。
#[tokio::test]
async fn id_token_teacher_passes() {
    let fx = fixture().await;
    let app = app_with_id().await;
    let seeded = common::seed_user(&app.store, "Teacher", vec!["class-A".to_string()]).await;
    let stu = common::seed_student(&app.store, "class-A", 9).await;
    let token = sign_id_token(fx, &claims_for(&seeded.user.id, ActorRole::Teacher));
    let (status, _) = common::body_json(
        common::call(
            &app.app,
            common::authed_get(&token, &format!("/api/students/{stu}/profile")),
        )
        .await,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK);
}

/// 角色映射：school_admin → Admin（可进角色守卫）；teacher → 403（守卫拒绝）。
#[tokio::test]
async fn id_role_maps_to_guard_roles() {
    let fx = fixture().await;
    let app = app_with_id().await;
    let admin = common::seed_user(&app.store, "Admin", vec![]).await;
    let teacher = common::seed_user(&app.store, "Teacher", vec![]).await;

    let admin_token = sign_id_token(fx, &claims_for(&admin.user.id, ActorRole::SchoolAdmin));
    let (status, _) = common::body_json(
        common::call(&app.app, common::authed_get(&admin_token, "/api/rules")).await,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK);

    let teacher_token = sign_id_token(fx, &claims_for(&teacher.user.id, ActorRole::Teacher));
    let (status, _) = common::body_json(
        common::call(&app.app, common::authed_get(&teacher_token, "/api/rules")).await,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::FORBIDDEN);
}

/// 中枢权限矩阵之外的 id 角色（学生）→ 401，且不回退 HS256。
#[tokio::test]
async fn id_role_outside_matrix_rejected() {
    let fx = fixture().await;
    let app = app_with_id().await;
    let seeded = common::seed_user(&app.store, "Teacher", vec![]).await;
    let token = sign_id_token(fx, &claims_for(&seeded.user.id, ActorRole::Student));
    let (status, _) =
        common::body_json(common::call(&app.app, common::authed_get(&token, "/api/rules")).await)
            .await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
}

/// 受众不符（别的产品的 token）→ 401，即使签名完全有效。
#[tokio::test]
async fn wrong_audience_rejected() {
    let fx = fixture().await;
    let app = app_with_id().await;
    let seeded = common::seed_user(&app.store, "Teacher", vec![]).await;
    let mut claims = claims_for(&seeded.user.id, ActorRole::Teacher);
    claims.aud = "drive".to_string();
    let token = sign_id_token(fx, &claims);
    let (status, _) = common::body_json(
        common::call(
            &app.app,
            common::authed_get(&token, &format!("/api/students/{}/profile", seeded.user.id)),
        )
        .await,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
}

/// 过期 id token → 401（有效期由共享客户端统一口径校验）。
#[tokio::test]
async fn expired_id_token_rejected() {
    let fx = fixture().await;
    let app = app_with_id().await;
    let seeded = common::seed_user(&app.store, "Teacher", vec![]).await;
    let mut claims = claims_for(&seeded.user.id, ActorRole::Teacher);
    let now = chrono::Utc::now().timestamp();
    claims.exp = now - 60;
    claims.iat = now - 3660;
    let token = sign_id_token(fx, &claims);
    let (status, _) =
        common::body_json(common::call(&app.app, common::authed_get(&token, "/api/rules")).await)
            .await;
    assert_eq!(status, axum::http::StatusCode::UNAUTHORIZED);
}

/// 迁移期双通道：id 模式下 HS256 存量 token 仍能通过回退通道访问。
#[tokio::test]
async fn hs256_legacy_token_falls_back() {
    let _fx = fixture().await;
    let app = app_with_id().await;
    let seeded = common::seed_user(&app.store, "Teacher", vec!["class-A".to_string()]).await;
    let stu = common::seed_student(&app.store, "class-A", 9).await;
    let token = common::bearer_token(&seeded);
    let (status, _) = common::body_json(
        common::call(
            &app.app,
            common::authed_get(&token, &format!("/api/students/{stu}/profile")),
        )
        .await,
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK);
}
