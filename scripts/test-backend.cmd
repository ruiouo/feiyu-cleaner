@echo off
rem ============================================================================
rem 跑后端全部单元测试
rem
rem 【为什么不用默认构建目录】
rem 项目所在盘（E:\03_Projects\ai\game1）带「低完整性标签」。cargo 把测试程序编到 target\ 下，
rem 会继承这个标签；低完整性进程写不进中完整性的 Temp 目录，于是所有「要建临时
rem 目录」的测试都会报「拒绝访问」，看起来像 44 个测试挂了，其实是环境问题。
rem 换到不带标签的目录（默认 %TEMP%\feiyu-test-build）编译，测试就全绿。
rem
rem 用法：scripts\test-backend.cmd
rem       scripts\test-backend.cmd mover      （只跑名称含 mover 的）
rem ============================================================================

cd /d "%~dp0..\src-tauri"

set "CLEAN_TARGET=%TEMP%\feiyu-test-build"
echo Building in: %CLEAN_TARGET%
echo Reason: the project drive carries a low-integrity label, which stops test
echo binaries from writing into the temp folder.
echo.

set "CARGO_TARGET_DIR=%CLEAN_TARGET%"
cargo test --lib %*

exit /b %ERRORLEVEL%