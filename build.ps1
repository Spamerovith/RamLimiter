# Сборка RamLimiter.
# 1) создаёт папки результата; 2) собирает во временную папку;
# 3) только при успехе заменяет содержимое папок "RamLimiter" и "Исходники".
$ErrorActionPreference = 'Stop'
$root   = $PSScriptRoot
$appDir = Join-Path $root 'RamLimiter'
$srcDir = Join-Path $root 'Исходники'
$target = 'E:\Claude all\Tools\tmp\ramlimiter-target'
$msvc   = 'E:\BuildTools\msvc\setup_x64.bat'

New-Item -ItemType Directory -Force $appDir, $srcDir | Out-Null

$env:CARGO_TARGET_DIR = $target
$ErrorActionPreference = 'Continue'
cmd /c "call `"$msvc`" && cd /d `"$root`" && cargo build --release 2>&1"
$ErrorActionPreference = 'Stop'
if ($LASTEXITCODE -ne 0) { Write-Error 'Сборка завершилась ошибкой, папки результата не изменены.'; exit 1 }

$exe = Join-Path $target 'release\RamLimiter.exe'
if (-not (Test-Path $exe)) { Write-Error 'RamLimiter.exe не найден'; exit 1 }

# Приложение. Если RamLimiter запущен из этой папки, его exe занят:
# переименовываем его в .exe.old (программа сама удалит его при следующем запуске).
$running = Join-Path $appDir 'RamLimiter.exe'
if (Test-Path $running) {
    try { Remove-Item $running -Force -ErrorAction Stop }
    catch {
        $old = "$running.old"
        Remove-Item $old -Force -ErrorAction SilentlyContinue
        Rename-Item $running 'RamLimiter.exe.old'
    }
}
Get-ChildItem $appDir -Force | Where-Object { $_.Name -ne 'RamLimiter.exe.old' } | Remove-Item -Recurse -Force
Copy-Item $exe $appDir

# Исходники (без target, результатов сборки и секретов)
Get-ChildItem $srcDir -Force | Remove-Item -Recurse -Force
foreach ($f in 'Cargo.toml', 'Cargo.lock', 'build.rs', 'build.ps1', 'release.ps1', '.gitignore', 'CLAUDE.md', 'README.md') {
    $p = Join-Path $root $f
    if (Test-Path $p) { Copy-Item $p $srcDir }
}
Copy-Item (Join-Path $root 'src') $srcDir -Recurse

Write-Host "Готово: $appDir\RamLimiter.exe"
