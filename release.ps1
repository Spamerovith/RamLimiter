# Выпуск новой версии RamLimiter на GitHub.
# Пример: .\release.ps1 -Version 1.0.1 -Notes "Что нового"
# Поднимает версию в Cargo.toml, собирает, коммитит, пушит и создаёт релиз с RamLimiter.exe.
# Установленные копии программы сами предложат обновиться.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Notes = ''
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
Set-Location $root

$ct = Join-Path $root 'Cargo.toml'
$text = [IO.File]::ReadAllText($ct)
$text = [regex]::Replace($text, '(?m)^version = "[^"]+"', "version = `"$Version`"", 1)
[IO.File]::WriteAllText($ct, $text)

& (Join-Path $root 'build.ps1')
if ($LASTEXITCODE -ne 0) { exit 1 }

$ErrorActionPreference = 'Continue'
git add -A
git commit -q -m "RamLimiter $Version"
git push -q origin main
if (-not $Notes) { $Notes = "RamLimiter $Version" }
$notesFile = Join-Path $env:TEMP 'ramlimiter-notes.md'
[IO.File]::WriteAllText($notesFile, $Notes, (New-Object Text.UTF8Encoding $false))
gh release create "v$Version" (Join-Path $root 'RamLimiter\RamLimiter.exe') --title "RamLimiter $Version" --notes-file $notesFile
Remove-Item $notesFile -ErrorAction SilentlyContinue
