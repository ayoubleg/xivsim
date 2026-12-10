@echo off
rem Minimal stand-in for the pkg-config program, used only by the `alsa-sys` build script when cross-building the Linux
rem binary from Windows (PKG_CONFIG points here, see env.ps1). It answers for the library `alsa` only: the link directory is
rem target-linux-audio (made by setup.ps1), the library is asound. Output is read by the `pkg-config` crate: forward slashes,
rem a backslash before each space.
setlocal
set "dir=%~dp0..\..\target-linux-audio"
for %%I in ("%dir%") do set "dir=%%~fI"
set "dir=%dir:\=/%"
set "dir=%dir: =\ %"
echo %* | findstr /c:"--modversion" >nul && (echo 1.2.0 & exit /b 0)
echo %* | findstr /c:"--libs" >nul && (echo -L%dir% -lasound & exit /b 0)
echo %* | findstr /c:"--cflags" >nul && (echo. & exit /b 0)
exit /b 0
