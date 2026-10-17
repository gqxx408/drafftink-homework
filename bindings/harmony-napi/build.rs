// 鸿蒙 NAPI 构建脚本。
//
// `napi_build_ohos::setup()` 负责：
//   - 设置正确的链接参数（指向 libace_napi.z.so 等鸿蒙 NAPI 运行时）；
//   - 在 `cargo build` 时顺带生成 `index.d.ts`（ArkTS 类型声明）。
//
// 必须在 `fn main()` 里第一行调用，且不能做其它会干扰链接的事。
fn main() {
    napi_build_ohos::setup();
}
