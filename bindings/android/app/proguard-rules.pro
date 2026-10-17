# ProGuard / R8 规则
#
# 症状是 release 才出现：debug 不混淆，所以混淆掉名字不会有任何症状，
# 一旦 minify 就是 `UnsatisfiedLinkError` / `NoSuchFieldException`。
# 验证方式：跑 release 包，不能只测 debug。
#
# ⚠️ R8 成员匹配语法的两个限制（2026-10-05 踩过）：
#   1. `*` / `***` 只匹配**标识符**（不含点），`com.sun.jna.*;` 会报
#      `Expected field or method name` —— 写类名前缀要用完整类型名。
#   2. `native <methods>;` 与成员名列表是两种语法，不要混写。

# ── uniffi 生成的绑定整体保留 ──
# uniffi 0.32 用**库名**做包名，所以是 uniffi.homework_android_uniffi。
# 整包保留最省事：JNA 反射要按名字找 native 方法
#（uniffi_homework_android_uniffi_fn_func_...），混淆后找不到。
-keep class uniffi.homework_android_uniffi.** { *; }
-keep class homework_android_uniffi.** { *; }

# ── JNA 反射层 ──
# JNA 把 native 函数指针绑到 Java 方法上，方法名不能变。
-keepclassmembers class * {
    native <methods>;
}

# JNA 自己的类（Native.loadLibrary 反射读系统库名）。
# ⚠️ 必须写**全限定名**，`com.sun.jna.*` 不是合法的成员名模式。
# （2026-10-05 实测：写 `com.sun.jna.*;` 会报 `Expected field or method name`。）
-keep class com.sun.jna.** { *; }

# JNA 的 Native 内核会反射调用这些静态入口
-keepclassmembers class com.sun.jna.** {
    public static *;
}

# JNA 里带 `java.awt` 引用（Native$AWT.getComponentID / getWindowID 等）——
# 那是给桌面 JVM 用的，Android 上不存在这些类，走不到那些分支。
# 但因为上面 `-keep class com.sun.jna.** { *; }` 保留了 Native$AWT，
# R8 就会去解析它的签名并报 "Missing class java.awt.Component"。
# `-dontwarn` 只压制这类警告，**不影响** JNA 在 Android 上真正用到的路径。
# （规则由 R8 自己生成：app/build/outputs/mapping/release/missing_rules.txt）
-dontwarn java.awt.**
-dontwarn javax.swing.**

# ── 回调接口的实现类 ──
# native 侧要回调 Kotlin 实现，方法名与签名必须保持。
-keepclassmembers class * implements uniffi.homework_android_uniffi.CoreEventCallback {
    public void onEvent(uniffi.homework_android_uniffi.CoreEvent);
    public void onError(uniffi.homework_android_uniffi.CoreException);
}
# 实现类本身也不能被移除（它可能被只经反射创建）
-keep class * implements uniffi.homework_android_uniffi.CoreEventCallback { *; }

# ── JNA 的 Callback / Structure 之类在 native 侧按类名查 ──
# uniffi 生成代码用 `object X : Structure` 传结构体，字段名不能变。
-keepclassmembers class uniffi.homework_android_uniffi.** {
    <fields>;
}

# ── Rust 侧崩溃栈可读性 ──
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile
# JNA 反射会读参数名做诊断
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
