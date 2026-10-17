@echo off
REM Wrapper around the OpenHarmony NDK clang for cargo cross-compiling to
REM aarch64-unknown-linux-ohos. Reads %OHOS_NDK_HOME% which (per napi-build-ohos
REM 1.2.0) must point at the SDK ROOT whose "native" subdir contains
REM native\llvm\bin\clang.exe and native\sysroot\.
set "NDK=%OHOS_NDK_HOME%"
if "%NDK%"=="" (
  echo [ohos-clang] ERROR: OHOS_NDK_HOME is not set (should point at the SDK root containing the "native" dir) 1>&2
  exit /b 1
)

REM cc-rs swallows clang's real stderr; tee it to a log AND to stderr so the
REM failure reason shows up in cargo's output.
set "LOG=%TEMP%\ohos-clang.log"
echo ===== %DATE% %TIME% ===== >> "%LOG%"
echo [args] %* >> "%LOG%"

"%NDK%\native\llvm\bin\clang.exe" -target aarch64-linux-ohos --sysroot="%NDK%\native\sysroot" -D__MUSL__ %* > "%TEMP%\ohos-clang.tmp" 2>&1
set "RC=%ERRORLEVEL%"
type "%TEMP%\ohos-clang.tmp" 1>&2
echo. >> "%LOG%"
type "%TEMP%\ohos-clang.tmp" >> "%LOG%"
echo [ohos-clang] clang exit=%RC% >> "%LOG%"
exit /b %RC%
