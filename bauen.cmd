@echo off
rem Baut dist\formwerk.zip (deutsch) und dist\englisch\formwerk.zip (braucht Rust mit wasm32-unknown-unknown und wasm-tools)
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
cargo test --release || exit /b 1
rem Ohne das stuenden die Ordner dieses Rechners in der Wasm-Datei
set "RUSTFLAGS=-C target-feature=+simd128 --remap-path-prefix=%USERPROFILE%=/build --remap-path-prefix=%CD%=/formwerk"
python uebersetzen.py || exit /b 1
call :paket package dist "" || exit /b 1
call :paket englisch\paket dist\englisch "--features englisch" || exit /b 1
echo Fertig: dist\formwerk.zip und dist\englisch\formwerk.zip
exit /b 0

:paket
cargo build --release --target wasm32-unknown-unknown %~3 || exit /b 1
wasm-tools component new target\wasm32-unknown-unknown\release\formwerk.wasm -o %1\formwerk.wasm || exit /b 1
findstr /m /i /c:"%USERNAME%" %1\formwerk.wasm >nul && (echo Benutzername in der Wasm-Datei gefunden & exit /b 1)
if not exist %2 mkdir %2
if exist %2\formwerk.zip del %2\formwerk.zip
"%SystemRoot%\System32\tar.exe" -a -c -f %2\formwerk.zip -C %1 plugin.json formwerk.wasm icons LICENSE README.md || exit /b 1
"%ProgramFiles%\SolidCraft\solidcraft-cli.exe" plugin check %2\formwerk.zip || exit /b 1
exit /b 0
