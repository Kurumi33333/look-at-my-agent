# Hook 探针：检查本机 CLI 版本与 Hook 配置位置（只读，不修改任何配置）
$ErrorActionPreference = "Continue"

function Show($name, $cmd) {
  Write-Host "== $name ==" -ForegroundColor Cyan
  try { & $cmd --version 2>&1 | Select-Object -First 1 } catch { Write-Host "  未安装" }
}

Show "Claude Code" "claude"
Show "Codex CLI" "codex"

Write-Host "`n== 配置位置（仅检测存在性）==" -ForegroundColor Cyan
$paths = @(
  "$env:USERPROFILE\.claude\settings.json",
  "$env:USERPROFILE\.claude",
  "$env:USERPROFILE\.codex\hooks.json",
  "$env:USERPROFILE\.codex\config.toml",
  "$env:USERPROFILE\.codex\sessions"
)
foreach ($p in $paths) {
  "{0,-52} {1}" -f $p, (Test-Path $p)
}

Write-Host "`n下一步：cargo run -p agent-signal-hook 并用真实 Hook 样本喂入（见 fixtures/）。" -ForegroundColor Yellow
