# Ember Echo · UI 截图基线生成/回归脚本
#
# 一条命令产出验收要求的全部 UI 基线图（窗口版；headless 无渲染后端，出不了图）：
#
#   pwsh tools/screenshots.ps1                       # 重拍 docs/screenshots/ 并更新 manifest.json
#   pwsh tools/screenshots.ps1 -Only combat,pause    # 只重拍指定场景
#   pwsh tools/screenshots.ps1 -Size 1920x1080       # 1920×1080 基线
#   pwsh tools/screenshots.ps1 -Check                # 重拍到 target/，与当前基线做 SHA + 像素差异对比
#
# 依赖：Windows + PowerShell 5.1/7+、Rust 工具链、可用的 GPU/显示环境（Bevy 窗口）。
# 截图由 `crates/app/src/screenshot.rs` 的 `--screenshot <path> --demo <name>` 完成：
# 固定 warmup 帧数后截主窗口并自动退出。
#
# 已知缺口（脚本会打印 GAP，不生成假图）：
# - skillbar10：10 格快捷栏目前只有数据层（app-core::SkillLoadout，#54），HUD 仍是 18 格。
# - aim_ground / aim_unit / aim_invalid：当前捕获的是 #39 已实现的指针目标反馈
#   （路径白点 / 锁定环 / 不可达红叉）；#55 的技能射程、形状与 AoE 预览尚未实现，
#   落地后需要重拍同名文件。

[CmdletBinding()]
param(
    # 只跑指定场景（逗号分隔）。
    [string[]]$Only = @(),
    # 输出目录；相对路径按仓库根解析。
    [string]$OutputDir = "docs/screenshots",
    # 固定分辨率（窗口与截图都是这个尺寸）。
    [ValidatePattern("^\d+x\d+$")]
    [string]$Size = "1280x720",
    # 重拍到 target/screenshots-check，与基线逐字节/SHA 对比后返回退出码。
    [switch]$Check,
    # 像素差异容忍度（百分比）；超过即判回归失败。
    [ValidateRange(0.0, 100.0)]
    [double]$MaxDiffPercent = 1.0,
    # 是否连缺口场景也尝试执行（默认跳过）。
    [switch]$IncludeBlocked,
    # 传给 cargo 的 --offline。
    [switch]$Offline
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$RepoRoot = Split-Path -Parent $PSScriptRoot
$Cargo = "cargo"

# 场景表：Name = 输出文件名；Demo = `--demo` 取值；Blocked = 缺口原因（有则默认跳过）。
$Scenarios = @(
    @{ Name = "combat";      Demo = "combat";      Note = "普通战斗（默认画面）" },
    @{ Name = "pause";       Demo = "pause";       Note = "暂停遮罩" },
    @{ Name = "reward";      Demo = "reward";      Note = "清波奖励" },
    @{ Name = "shop";        Demo = "shop";        Note = "波间商店" },
    @{ Name = "event";       Demo = "event";       Note = "幕间事件（血祭坛）" },
    @{ Name = "result";      Demo = "result";      Note = "结算（通关）" },
    @{ Name = "profile";     Demo = "profile";     Note = "跨局档案/成就" },
    @{ Name = "skillbar10";  Demo = "skillbar10";  Blocked = "10 格快捷栏只有数据层（#54），HUD 仍旧 18 格" },
    @{ Name = "aim_ground";  Demo = "aim_ground";  Note = "指针目标反馈：#39 路径白点（#55 AimPreview 未实现）" },
    @{ Name = "aim_unit";    Demo = "aim_unit";    Note = "指针目标反馈：#39 锁定环/射程圈（#55 AimPreview 未实现）" },
    @{ Name = "aim_invalid"; Demo = "aim_invalid"; Note = "指针目标反馈：#39 不可达红叉（#55 AimPreview 未实现）" },
    @{ Name = "enemy_casts"; Demo = "enemy_casts"; Note = "敌方前摇：顶栏 3 行 + 头顶倒计时 + 预警圈" },
    @{ Name = "occlusion";   Demo = "occlusion";   Note = "墙体遮挡淡出：单位站在墙北侧，整墙淡到 0.66、角色轮廓仍可读" }
)

# 全量场景表（`-Only` 过滤后仍要用它决定 manifest 的顺序与缺口）。
$AllScenarios = $Scenarios

if ($Only.Count -gt 0) {
    $wanted = @{}
    # 从外部 shell 调用时整个 "a,b" 会作为一个字符串进来，这里统一按逗号再拆一次。
    foreach ($name in $Only) {
        foreach ($part in ($name -split ',')) {
            $trimmed = $part.Trim()
            if ($trimmed) { $wanted[$trimmed] = $true }
        }
    }
    $Scenarios = @($Scenarios | Where-Object { $wanted.ContainsKey($_.Name) })
    if ($Scenarios.Count -eq 0) {
        Write-Error "没有匹配的场景；可选：combat, pause, reward, shop, event, result, profile, skillbar10, aim_ground, aim_unit, aim_invalid, enemy_casts, occlusion"
    }
}

function Resolve-RepoPath([string]$path) {
    if ([System.IO.Path]::IsPathRooted($path)) { return $path }
    return (Join-Path $RepoRoot $path)
}

$BaseDir = Resolve-RepoPath $OutputDir
$CaptureDir = if ($Check) { Join-Path $RepoRoot "target/screenshots-check" } else { $BaseDir }

New-Item -ItemType Directory -Force -Path $CaptureDir | Out-Null

# ---------------------------------------------------------------------------
# 构建一次，避免每个场景都触发 cargo 的依赖检查。
# ---------------------------------------------------------------------------
$buildArgs = @("build", "-p", "app")
if ($Offline) { $buildArgs += "--offline" }
Write-Host "==> cargo $($buildArgs -join ' ')"
& $Cargo @buildArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（exit $LASTEXITCODE）" }

function Get-PngSize([string]$path) {
    $bytes = [System.IO.File]::ReadAllBytes($path)
    if ($bytes.Length -lt 24) { return @{ Width = 0; Height = 0 } }
    # 必须显式转 [int]：PowerShell 的 -shl 会保留左操作数类型，
    # [byte] 5 -shl 8 直接溢出成 0（不是 1280）。
    $width = ([int]$bytes[16] -shl 24) -bor ([int]$bytes[17] -shl 16) -bor ([int]$bytes[18] -shl 8) -bor [int]$bytes[19]
    $height = ([int]$bytes[20] -shl 24) -bor ([int]$bytes[21] -shl 16) -bor ([int]$bytes[22] -shl 8) -bor [int]$bytes[23]
    return @{ Width = $width; Height = $height }
}

# 像素差异：隔点采样（step=4）后统计不同像素百分比。
# 实时动画（呼吸环/脉冲）会让少数像素漂移，用 MaxDiffPercent 容忍；布局变化会远超阈值。
$DrawingReady = $false
try {
    Add-Type -AssemblyName System.Drawing -ErrorAction Stop
    $DrawingReady = $true
} catch {
    Write-Warning "System.Drawing 不可用：-Check 退化为 SHA-256 逐字节比较。"
}

function Get-PixelDiffPercent([string]$leftPath, [string]$rightPath) {
    $left = $null
    $right = $null
    try {
        $left = [System.Drawing.Bitmap]::FromFile($leftPath)
        $right = [System.Drawing.Bitmap]::FromFile($rightPath)
        if ($left.Width -ne $right.Width -or $left.Height -ne $right.Height) { return 100.0 }
        $step = 4
        $differing = 0
        $sampled = 0
        for ($y = 0; $y -lt $left.Height; $y += $step) {
            for ($x = 0; $x -lt $left.Width; $x += $step) {
                $sampled++
                if ($left.GetPixel($x, $y).ToArgb() -ne $right.GetPixel($x, $y).ToArgb()) { $differing++ }
            }
        }
        if ($sampled -eq 0) { return 100.0 }
        return 100.0 * $differing / $sampled
    } finally {
        if ($null -ne $left) { $left.Dispose() }
        if ($null -ne $right) { $right.Dispose() }
    }
}

# ---------------------------------------------------------------------------
# 逐场景截图。
# ---------------------------------------------------------------------------
$results = @()
$gaps = @()
foreach ($scenario in $Scenarios) {
    $name = $scenario.Name
    if ($scenario.ContainsKey("Blocked") -and -not $IncludeBlocked) {
        Write-Host ("GAP  {0,-12} {1}" -f $name, $scenario.Blocked)
        $gaps += [ordered]@{ name = $name; reason = $scenario.Blocked }
        continue
    }

    $file = Join-Path $CaptureDir ("{0}.png" -f $name)
    if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file -Force }

    $runArgs = @("run", "-q", "-p", "app")
    if ($Offline) { $runArgs += "--offline" }
    $runArgs += @("--", "--screenshot", $file, "--demo", $scenario.Demo, "--window-size", $Size)

    Write-Host ("==> {0,-12} demo={1}" -f $name, $scenario.Demo)
    & $Cargo @runArgs
    if ($LASTEXITCODE -ne 0) { throw "场景 $name 截图失败（exit $LASTEXITCODE）" }
    if (-not (Test-Path -LiteralPath $file)) { throw "场景 $name 未产出文件：$file" }

    # 注意：变量名不能叫 $size —— PowerShell 变量名不区分大小写，会和 -Size 参数撞名。
    $dims = Get-PngSize $file
    $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    $bytes = (Get-Item -LiteralPath $file).Length
    $results += [ordered]@{
        name    = $name
        file    = ("{0}.png" -f $name)
        demo    = $scenario.Demo
        width   = $dims.Width
        height  = $dims.Height
        bytes   = $bytes
        sha256  = $hash
        note    = $scenario.Note
    }
    Write-Host ("     {0}  {1}x{2}  {3} bytes  {4}" -f $name, $dims.Width, $dims.Height, $bytes, $hash.Substring(0, 12))
}

# ---------------------------------------------------------------------------
# 回归对比：当前捕获 vs 基线目录（SHA-256 + 可选的像素差异百分比）。
# ---------------------------------------------------------------------------
if ($Check) {
    Write-Host ""
    Write-Host "==> 与基线对比：$BaseDir（容差 $MaxDiffPercent%）"
    $failed = $false
    foreach ($row in $results) {
        $baseline = Join-Path $BaseDir $row.file
        if (-not (Test-Path -LiteralPath $baseline)) {
            Write-Host ("MISS {0,-12} 基线缺图" -f $row.name)
            $failed = $true
            continue
        }
        $baselineHash = (Get-FileHash -LiteralPath $baseline -Algorithm SHA256).Hash
        if ($baselineHash -eq $row.sha256) {
            Write-Host ("SAME {0,-12} {1}" -f $row.name, $row.sha256.Substring(0, 12))
            continue
        }
        if ($DrawingReady) {
            $diff = Get-PixelDiffPercent $baseline (Join-Path $CaptureDir $row.file)
            if ($diff -le $MaxDiffPercent) {
                Write-Host ("NEAR {0,-12} 像素差异 {1:N3}%（容差内，动画相位）" -f $row.name, $diff)
            } else {
                Write-Host ("DIFF {0,-12} 像素差异 {1:N3}% 超过容差 {2}%" -f $row.name, $diff, $MaxDiffPercent)
                $failed = $true
            }
        } else {
            Write-Host ("DIFF {0,-12} 基线 {1} 当前 {2}" -f $row.name, $baselineHash.Substring(0, 12), $row.sha256.Substring(0, 12))
            $failed = $true
        }
    }
    if ($gaps.Count -gt 0) { Write-Host ("GAP  {0} 个场景未产出（见上方原因）" -f $gaps.Count) }
    if ($failed) {
        Write-Host "回归失败：存在超出容差的差异或缺图；人工确认后重跑不带 -Check 以更新基线。"
        exit 1
    }
    Write-Host "回归通过：全部场景在容差内。"
    exit 0
}

# ---------------------------------------------------------------------------
# 写 manifest（机器可读的核对清单：尺寸、字节数、哈希、demo）。
# ---------------------------------------------------------------------------
$manifestPath = Join-Path $CaptureDir "manifest.json"

# `-Only` 只拍了一部分场景：和已有 manifest 合并，别把其余条目冲掉。
$entries = [ordered]@{}
if ($Only.Count -gt 0 -and (Test-Path -LiteralPath $manifestPath)) {
    try {
        $previous = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        foreach ($row in @($previous.scenarios)) {
            if ($null -ne $row) { $entries[[string]$row.name] = $row }
        }
    } catch {
        Write-Warning "旧 manifest 读取失败，本次只写已拍场景：$($_.Exception.Message)"
    }
}
foreach ($row in $results) { $entries[[string]$row.name] = $row }
# 顺序永远跟完整场景表走；缺口是场景表里自带的原因，与本次拍了哪些无关。
$ordered = @()
foreach ($scenario in $AllScenarios) {
    if ($entries.Contains($scenario.Name)) { $ordered += $entries[$scenario.Name] }
}
$allGaps = @()
foreach ($scenario in $AllScenarios) {
    if ($scenario.ContainsKey("Blocked") -and -not $entries.Contains($scenario.Name)) {
        $allGaps += [ordered]@{ name = $scenario.Name; reason = $scenario.Blocked }
    }
}

$manifest = [ordered]@{
    generated_by = "tools/screenshots.ps1"
    size         = $Size
    scenarios    = $ordered
    gaps         = $allGaps
}
$json = $manifest | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($manifestPath, $json, [System.Text.UTF8Encoding]::new($false))
Write-Host ""
Write-Host ("基线已写入 {0}" -f $CaptureDir)
Write-Host ("清单：{0}" -f $manifestPath)
if ($allGaps.Count -gt 0) {
    Write-Host ("未产出 {0} 个场景（已记入 manifest.gaps）：{1}" -f $allGaps.Count, (($allGaps | ForEach-Object { $_.name }) -join ", "))
}
exit 0
