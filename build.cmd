@echo off
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Install Rust from https://rustup.rs/ with the MSVC toolchain, then reopen this window.
  echo The Rust installer may also require Visual Studio C++ Build Tools.
  pause
  exit /b 1
)
cargo build --release
if errorlevel 1 (
  pause
  exit /b 1
)
echo Built target\release\carddock.exe
pause
