# 一键验证：格式 + 单测 + 前端构建
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "== cargo fmt --check ==" -ForegroundColor Cyan
cargo fmt --all -- --check

Write-Host "== cargo test ==" -ForegroundColor Cyan
cargo test --workspace

if ($args -contains "-with-ui") {
  Write-Host "== ui build ==" -ForegroundColor Cyan
  Push-Location ui
  if (-not (Test-Path node_modules)) { npm install --no-audit --no-fund }
  npm run build
  Pop-Location
}
Write-Host "OK" -ForegroundColor Green
