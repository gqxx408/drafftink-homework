@echo off
REM Wrapper around the OpenHarmony NDK clang++ for cargo cross-compiling to
REM aarch64-unknown-linux-ohos. Reads %OHOS_NDK_HOME% (must point at the NDK
REM "native" dir containing llvm\bin\clang++.exe and sysroot\).
set "NDK=%OHOS_NDK_HOME%"
if "%NDK%"=="" (
  echo [ohos-clang++] ERROR: OHOS_NDK_HOME is not set (should point at the SDK root containing the "native" dir) 1>&2
  exit /b 1
)

set "LOG=%TEMP%\ohos-clang.log"
echo ===== %DATE% %TIME% (clang++) ===== >> "%LOG%"
echo [args] %* >> "%LOG%"

"%NDK%\native\llvm\bin\clang++.exe" -target aarch64-linux-ohos --sysroot="%NDK%\native\sysroot" -D__MUSL__ %* > "%TEMP%\ohos-clang.tmp" 2>&1
set "RC=%ERRORLEVEL%"
type "%TEMP%\ohos-clang.tmp" 1>&2
echo. >> "%LOG%"
type "%TEMP%\ohos-clang.tmp" >> "%LOG%"
echo [ohos-clang++] clang++ exit=%RC% >> "%LOG%"
exit /b %RC%
