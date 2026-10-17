// Root build script.
//
// NOTE: comments in this file are intentionally ASCII. Gradle's Kotlin DSL
// script compiler reads .kts as Latin-1 unless told otherwise, so CJK text
// here surfaces as mojibake ("Unresolved reference: <garbage>").
// Rust sources (.rs) are read as UTF-8 by rustc and can keep Chinese comments.
//
// The Rust side does NOT go through Gradle: the .so is built by
// scripts/build-android.sh via cargo-ndk, then copied into
// bindings/android-uniffi/gen/android/jniLibs/ (wired up in
// app/build.gradle.kts).
//
// We deliberately avoid the cargo-ndk Gradle plugin: it wants Gradle to own the
// whole cargo lifecycle, but we need an explicit two-step build
//   1) cargo build --lib              -> produce lib + uniffi metadata
//   2) touch build.rs && cargo build  -> bindgen reads fresh metadata -> .kt
// A shell script orchestrates that far more clearly, and it does not fight
// the IDE's Gradle sync.
plugins {
    id("com.android.application") version "8.2.2" apply false
    id("org.jetbrains.kotlin.android") version "1.9.22" apply false
    // ⚠️ Compose 在 Kotlin 1.9.x 用 `composeOptions.kotlinCompilerExtensionVersion`
    // （见 app/build.gradle.kts），**不要**用 `org.jetbrains.kotlin.plugin.compose` 插件——
    // 那个插件只在 Kotlin 2.0+ 才发布，1.9.22 这个坐标在 Gradle Plugin Portal 上
    // 不存在，会报 "Plugin [id: 'org.jetbrains.kotlin.plugin.compose', version: '1.9.22']
    // was not found"（2026-10-05 实测踩到）。
}
