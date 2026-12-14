# Ember Echo · 手写场景体素地形生成器（YT-36）
#
# 两张手写地图从 24×16 / 20×20 扩到 90×51（= 1920×1080 视口约 3 倍），
# 4590 格不手敲：固定 seed + 固定参数，一键重跑产出逐字节相同的
# `data/voxel/{forest_clearing,island_shallow}.voxel.scn.json`。
#
#   pwsh tools/generate_voxel_maps.ps1              # 重新生成两张地图
#   pwsh tools/generate_voxel_maps.ps1 -Check       # 只校验：生成结果与磁盘 SHA 一致 + 场景坐标可走
#   pwsh tools/generate_voxel_maps.ps1 -Preview     # 额外打印 ASCII 缩略图
#
# 设计约束（与 issue 验收一一对应）：
# - 森林：保留老 24×16 空地核心（含 (14,6) 2 格高岩石墙、 (15..18,9..11) 水面），
#   向东南扩出森林、湖泊与 Boss 空地；老边界开 3 个门。
# - 岛图：浅水群岛 + 陆桥，东岛是开阔 Boss 区。
# - 每张图的全部可走格必须与玩家出生点连通；不连通的小块会被填成树（确定性）。
# - 出生/波次坐标由 `data/scenes/*.scene.scn.json` 手写（密度另单），本脚本在生成后
#   校验它们都在界内、可走、与出生点连通；`-Check` 也做这项校验。
#
# 脚本只写体素数据，不写场景文件：波次密度/数量由卷宗的单子继续在场景 JSON 上调整。

[CmdletBinding()]
param(
    # 体素输出目录；相对路径按仓库根解析。
    [string]$OutputDir = (Join-Path $PSScriptRoot '..\data\voxel'),
    # 场景目录（只读，用于校验出生/波次坐标）。
    [string]$SceneDir = (Join-Path $PSScriptRoot '..\data\scenes'),
    # 只校验，不写文件。
    [switch]$Check,
    # 打印 ASCII 缩略图（坐标核对用）。
    [switch]$Preview
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir = Join-Path $RepoRoot $OutputDir }
if (-not [System.IO.Path]::IsPathRooted($SceneDir)) { $SceneDir = Join-Path $RepoRoot $SceneDir }

# ---------------------------------------------------------------------------
# 确定性噪声（不依赖 Get-Random / 全局随机源）
# ---------------------------------------------------------------------------

# 32 位整数哈希（xorshift 混合）。同 (x, y, seed) 永远同值。
function Get-HashBits([int]$x, [int]$y, [int]$seed) {
    # 注意用 [uint64] 掩码：PowerShell 的 0xFFFFFFFF 字面量是 Int32 -1，-band 它等于不截断。
    $mask = [uint64]4294967295
    $h = ([uint64]$x * 73856093 + [uint64]$y * 19349663 + [uint64]$seed * 83492791) -band $mask
    $h = ($h -bxor ($h -shr 13)) -band $mask
    $h = ($h * 1274126177) -band $mask
    $h = ($h -bxor ($h -shr 16)) -band $mask
    return $h
}

function Get-Hash01([int]$x, [int]$y, [int]$seed) {
    return (Get-HashBits $x $y $seed) / 4294967295.0
}

# 双线性插值的 value noise（格点间距 `cell`），返回 0.0..1.0。
function Get-ValueNoise([double]$x, [double]$y, [int]$cell, [int]$seed) {
    $gx = [math]::Floor($x / $cell)
    $gy = [math]::Floor($y / $cell)
    $fx = ($x / $cell) - $gx
    $fy = ($y / $cell) - $gy
    $sx = $fx * $fx * (3.0 - 2.0 * $fx)
    $sy = $fy * $fy * (3.0 - 2.0 * $fy)
    $v00 = Get-Hash01 ([int]$gx) ([int]$gy) $seed
    $v10 = Get-Hash01 (([int]$gx) + 1) ([int]$gy) $seed
    $v01 = Get-Hash01 ([int]$gx) (([int]$gy) + 1) $seed
    $v11 = Get-Hash01 (([int]$gx) + 1) (([int]$gy) + 1) $seed
    $a = $v00 + ($v10 - $v00) * $sx
    $b = $v01 + ($v11 - $v01) * $sx
    return $a + ($b - $a) * $sy
}

# ---------------------------------------------------------------------------
# 地图网格小工具（1D 数组，索引 = y * width + x）
# ---------------------------------------------------------------------------

function New-Grid([int]$width, [int]$height, $fill) {
    # object[]（不是 string[]）：string[] 会把 $null 元素存成 ""，让「无实体」判空失效。
    $grid = New-Object 'object[]' ($width * $height)
    for ($i = 0; $i -lt $grid.Length; $i++) { $grid[$i] = $fill }
    return , $grid
}

function Set-FloorAt($map, [int]$x, [int]$y, [string]$material) {
    $map.Floor[$y * $map.Width + $x] = $material
}

function Test-Liquid($map, [string]$material) {
    return $map.Liquids -contains $material
}

function Set-SolidAt($map, [int]$x, [int]$y, [string]$material) {
    # 不在水面上长树/石头：液体是地形的一部分。
    if (Test-Liquid $map $map.Floor[$y * $map.Width + $x]) { return }
    $map.Solid[$y * $map.Width + $x] = $material
}

function Clear-SolidAt($map, [int]$x, [int]$y) {
    if (Test-InBounds $map $x $y) { $map.Solid[$y * $map.Width + $x] = $null }
}

function Test-InBounds($map, [int]$x, [int]$y) {
    return $x -ge 0 -and $x -lt $map.Width -and $y -ge 0 -and $y -lt $map.Height
}

function Test-Walkable($map, [int]$x, [int]$y) {
    if (-not (Test-InBounds $map $x $y)) { return $false }
    $i = $y * $map.Width + $x
    if ($null -ne $map.Solid[$i]) { return $false }
    return -not (Test-Liquid $map $map.Floor[$i])
}

function Add-RectFloor($map, [int]$x0, [int]$y0, [int]$x1, [int]$y1, [string]$material) {
    for ($y = $y0; $y -le $y1; $y++) {
        for ($x = $x0; $x -le $x1; $x++) {
            if (Test-InBounds $map $x $y) { Set-FloorAt $map $x $y $material }
        }
    }
}

# 只铺在非液体上的路（路面不跨水）。
function Add-PathRect($map, [int]$x0, [int]$y0, [int]$x1, [int]$y1, [string]$material) {
    for ($y = $y0; $y -le $y1; $y++) {
        for ($x = $x0; $x -le $x1; $x++) {
            if (-not (Test-InBounds $map $x $y)) { continue }
            $i = $y * $map.Width + $x
            if (Test-Liquid $map $map.Floor[$i]) { continue }
            $map.Floor[$i] = $material
            $map.PathMask[$i] = $true
        }
    }
}

function Add-EllipseFloor($map, [double]$cx, [double]$cy, [double]$rx, [double]$ry, [string]$material) {
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $dx = ($x - $cx) / $rx
            $dy = ($y - $cy) / $ry
            if ($dx * $dx + $dy * $dy -le 1.0) { Set-FloorAt $map $x $y $material }
        }
    }
}

# 从出生点 BFS（4 邻域），返回 bool[]：该格是否与出生点连通。
function Get-Reachable($map, [int]$startX, [int]$startY) {
    $seen = New-Object 'bool[]' ($map.Width * $map.Height)
    if (-not (Test-Walkable $map $startX $startY)) {
        throw "出生点 ($startX,$startY) 不可走"
    }
    $queue = [System.Collections.Generic.Queue[int]]::new()
    $start = $startY * $map.Width + $startX
    $queue.Enqueue($start)
    $seen[$start] = $true
    while ($queue.Count -gt 0) {
        $index = $queue.Dequeue()
        $x = $index % $map.Width
        $y = [int][math]::Floor($index / $map.Width)
        foreach ($offset in @((-1, 0), (1, 0), (0, -1), (0, 1))) {
            $nx = $x + $offset[0]
            $ny = $y + $offset[1]
            if (-not (Test-Walkable $map $nx $ny)) { continue }
            $next = $ny * $map.Width + $nx
            if ($seen[$next]) { continue }
            $seen[$next] = $true
            $queue.Enqueue($next)
        }
    }
    return , $seen
}

# 把所有与出生点不连通的可走小块填成树：保证「可走格连通」这条验收是数据自带的，
# 而不是靠测试发现的偶然。
function Repair-Connectivity($map, [int]$startX, [int]$startY) {
    $seen = Get-Reachable $map $startX $startY
    $filled = 0
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if ($seen[$i]) { continue }
            if (-not (Test-Walkable $map $x $y)) { continue }
            $map.Solid[$i] = 'tree'
            $filled++
        }
    }
    if ($filled -gt 0) {
        Write-Host ("    连通性修复：{0} 个孤立可走格填成树" -f $filled)
    }
    $seen = Get-Reachable $map $startX $startY
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if ((Test-Walkable $map $x $y) -and -not $seen[$i]) {
                throw ("连通性修复失败：({0},{1}) 仍不可达" -f $x, $y)
            }
        }
    }
}

# ---------------------------------------------------------------------------
# 森林空地：保留老 24×16 核心（含遮挡墙夹具），向东南扩到 90×51
# ---------------------------------------------------------------------------

function New-ForestMap {
    # y=0 是北（世界坐标 +y 向下），x 向东。
    $map = [ordered]@{
        Id        = 'forest_clearing'
        Width     = 90
        Height    = 51
        Materials = [ordered]@{
            grass     = [ordered]@{ class = 'passable'; color = '#4a7c3f'; occluder = $false; cover = 0.0; structure_hp = 10 }
            dry_grass = [ordered]@{ class = 'passable'; color = '#8a8a3a'; occluder = $false; cover = 0.0; structure_hp = 5 }
            dirt      = [ordered]@{ class = 'passable'; color = '#6b4f2a'; occluder = $false; cover = 0.0; structure_hp = 20 }
            water     = [ordered]@{ class = 'liquid'; color = '#2f6f8f'; occluder = $false; cover = 0.0; structure_hp = 0 }
            tree      = [ordered]@{ class = 'solid'; color = '#2f5d2f'; occluder = $true; cover = 0.5; structure_hp = 120; height = 0.0 }
            rock      = [ordered]@{ class = 'solid'; color = '#7a7a7a'; occluder = $true; cover = 0.6; structure_hp = 90; height = 2.0 }
        }
        Liquids   = @('water')
    }
    $map.Floor = New-Grid $map.Width $map.Height 'grass'
    $map.Solid = New-Grid $map.Width $map.Height $null
    $map.PathMask = New-Object 'bool[]' ($map.Width * $map.Height)

    # 1) 干草斑块（低频噪声），让大草坪有层次。
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            if ((Get-ValueNoise $x $y 9 101) -gt 0.62) { Set-FloorAt $map $x $y 'dry_grass' }
        }
    }

    # 2) 水体：老水池（15..18, 9..11）+ 中央湖 + 南侧小池塘。
    Add-RectFloor $map 15 9 18 11 'water'
    Add-EllipseFloor $map 52 18 9 6 'water'
    Add-EllipseFloor $map 30 42 4 3 'water'

    # 湖岸铺一圈泥地（只在陆地上）。
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if (Test-Liquid $map $map.Floor[$i]) { continue }
            $nearWater = $false
            for ($dy = -1; $dy -le 1 -and -not $nearWater; $dy++) {
                for ($dx = -1; $dx -le 1; $dx++) {
                    $nx = $x + $dx
                    $ny = $y + $dy
                    if (-not (Test-InBounds $map $nx $ny)) { continue }
                    if (Test-Liquid $map $map.Floor[$ny * $map.Width + $nx]) {
                        $nearWater = $true
                        break
                    }
                }
            }
            if ($nearWater) { $map.Floor[$i] = 'dirt' }
        }
    }

    # 3) 老空地的土路（与旧数据一致）。
    Add-PathRect $map 11 1 12 14 'dirt'
    Add-PathRect $map 1 12 14 12 'dirt'
    # 南门 → 主干道 → Boss 空地西口。
    Add-PathRect $map 11 15 13 30 'dirt'
    Add-PathRect $map 13 29 58 30 'dirt'
    # 东门 → 北侧林道 → 南下接主干道。
    Add-PathRect $map 23 5 42 7 'dirt'
    Add-PathRect $map 39 7 40 29 'dirt'
    # 北侧林道 → Boss 空地北口。
    Add-PathRect $map 69 7 70 24 'dirt'
    # 南门外的岔路，去南侧小池塘。
    Add-PathRect $map 11 30 13 40 'dirt'
    Add-PathRect $map 13 39 26 40 'dirt'

    # 4) 老 24×16 空地核心：原样保留，只在老南墙/东墙开 3 个门。
    #    T=tree R=rock .=grass ,=dry_grass d=dirt ~=water
    $core = @(
        'TTTTTTTTTTTTTTTTTTTTTTTT',
        'T......................T',
        'T...,,,................T',
        'T...,,,..............T.T',
        'T....T............,,,..T',
        'T.................,,,..T',
        'T........T....R.T......T',
        'T......................T',
        'T...........d..........T',
        'T...........d..~~~~....T',
        'T......T....dT.~~~~....T',
        'T...........d..~~~~....T',
        'Tdddddddddddddd....T.,,T',
        'T..........dd........,,T',
        'T..........dd..........T',
        'TTTTTTTTTTTddTTTTTTTTTTT'
    )
    for ($y = 0; $y -lt $core.Count; $y++) {
        $row = $core[$y]
        for ($x = 0; $x -lt $row.Length; $x++) {
            $ch = [string]$row[$x]
            switch ($ch) {
                'T' { Set-SolidAt $map $x $y 'tree' }
                'R' { Set-SolidAt $map $x $y 'rock' }
                '~' { Set-FloorAt $map $x $y 'water' }
                'd' { Set-FloorAt $map $x $y 'dirt' }
                ',' { Set-FloorAt $map $x $y 'dry_grass' }
                default { Set-FloorAt $map $x $y 'grass' }
            }
        }
    }
    # 南墙门 (19..21,15) 与东墙门 (23, 5..7 / 11..13)：把老边界打开。
    for ($y = 5; $y -le 7; $y++) { Clear-SolidAt $map 23 $y }
    for ($y = 11; $y -le 13; $y++) { Clear-SolidAt $map 23 $y }
    for ($x = 19; $x -le 21; $x++) { Clear-SolidAt $map $x 15 }
    Add-PathRect $map 19 15 21 15 'dirt'
    Add-PathRect $map 22 5 23 7 'dirt'
    Add-PathRect $map 22 11 23 13 'dirt'

    # 5) 全图外圈树墙（老核心的北/西边界与之重合）。
    for ($x = 0; $x -lt $map.Width; $x++) {
        Set-SolidAt $map $x 0 'tree'
        Set-SolidAt $map $x ($map.Height - 1) 'tree'
    }
    for ($y = 0; $y -lt $map.Height; $y++) {
        Set-SolidAt $map 0 $y 'tree'
        Set-SolidAt $map ($map.Width - 1) $y 'tree'
    }

    # 6) 成片树林：低频噪声成簇 + 高频噪声补孤树；避开老核心、道路与 Boss 空地。
    $arenaCx = 70.0; $arenaCy = 32.0; $arenaRx = 13.0; $arenaRy = 10.0
    for ($y = 1; $y -lt $map.Height - 1; $y++) {
        for ($x = 1; $x -lt $map.Width - 1; $x++) {
            if ($x -lt 26 -and $y -lt 17) { continue } # 老核心已手工布置
            $i = $y * $map.Width + $x
            if ($null -ne $map.Solid[$i]) { continue }
            if (Test-Liquid $map $map.Floor[$i]) { continue }
            if ($map.PathMask[$i]) { continue }
            # 让树离路至少 1 格，避免把小径夹死。
            $nearPath = $false
            for ($dy = -1; $dy -le 1 -and -not $nearPath; $dy++) {
                for ($dx = -1; $dx -le 1; $dx++) {
                    $nx = $x + $dx; $ny = $y + $dy
                    if ((Test-InBounds $map $nx $ny) -and $map.PathMask[$ny * $map.Width + $nx]) { $nearPath = $true; break }
                }
            }
            if ($nearPath) { continue }
            $adx = ($x - $arenaCx) / ($arenaRx + 2.0)
            $ady = ($y - $arenaCy) / ($arenaRy + 2.0)
            if ($adx * $adx + $ady * $ady -le 1.0) { continue } # 空地留给 Boss 区
            $cluster = Get-ValueNoise $x $y 6 202
            $single = Get-ValueNoise $x $y 2 203
            if ($cluster -gt 0.70 -or $single -gt 0.93) { $map.Solid[$i] = 'tree' }
        }
    }

    # 7) 岩石露头：2 格高，做掩体/绕后点（老 (14,6) 之外再加几处）。
    $outcrops = @(
        @(24, 20, 28, 20),
        @(34, 8, 35, 9),
        @(44, 38, 46, 39),
        @(57, 12, 57, 14),
        @(26, 34, 28, 35),
        @(84, 6, 84, 8)
    )
    foreach ($rect in $outcrops) {
        for ($y = $rect[1]; $y -le $rect[3]; $y++) {
            for ($x = $rect[0]; $x -le $rect[2]; $x++) {
                if ((Test-InBounds $map $x $y) -and -not $map.PathMask[$y * $map.Width + $x]) {
                    Set-SolidAt $map $x $y 'rock'
                }
            }
        }
    }

    # 8) Boss 空地：开阔草地 + 石/树边界环（西/北/南三个入口）+ 四根掩体石柱。
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $dx = ($x - $arenaCx) / $arenaRx
            $dy = ($y - $arenaCy) / $arenaRy
            $d = [math]::Sqrt($dx * $dx + $dy * $dy)
            if ($d -lt 0.92) { continue }
            if ($d -gt 1.12) { continue }
            $angle = [math]::Atan2($y - $arenaCy, $x - $arenaCx)
            $gap = $false
            foreach ($gate in @([math]::PI, (-[math]::PI / 2), ([math]::PI / 2))) {
                $delta = [math]::Abs([math]::Atan2([math]::Sin($angle - $gate), [math]::Cos($angle - $gate)))
                if ($delta -lt 0.30) { $gap = $true }
            }
            if ($gap) { continue }
            if ($map.PathMask[$y * $map.Width + $x]) { continue }
            if (($x + $y) % 2 -eq 0) { Set-SolidAt $map $x $y 'rock' } else { Set-SolidAt $map $x $y 'tree' }
        }
    }
    foreach ($pillar in @(@(64, 29), @(76, 29), @(64, 35), @(76, 35))) {
        Set-SolidAt $map $pillar[0] $pillar[1] 'rock'
    }

    # 9) 连通性兜底 + 夹具断言。
    Repair-Connectivity $map 11 8
    Assert-ForestFixtures $map
    return $map
}

function Assert-ForestFixtures($map) {
    if (-not (Test-Walkable $map 14 5)) { throw '夹具缺失：occlusion 站位 (14,5) 不可走' }
    $rockIndex = 6 * $map.Width + 14
    if ($map.Solid[$rockIndex] -ne 'rock') { throw '夹具缺失：(14,6) 不是 2 格高岩石墙' }
    if ($map.Floor[9 * $map.Width + 15] -ne 'water') { throw '夹具缺失：aim_invalid 水面 (15,9) 不在' }
    if ((Test-Walkable $map 15 9)) { throw '夹具错误：(15,9) 水面不应可走' }
}

# ---------------------------------------------------------------------------
# 浅滩群岛：浅水 + 陆桥 + 东岛 Boss 空地
# ---------------------------------------------------------------------------

function New-IslandMap {
    $map = [ordered]@{
        Id        = 'island_shallow'
        Width     = 90
        Height    = 51
        Materials = [ordered]@{
            dirt       = [ordered]@{ class = 'passable'; color = '#6b4f2a'; occluder = $false; cover = 0.0; structure_hp = 20 }
            grass      = [ordered]@{ class = 'passable'; color = '#4a7c3f'; occluder = $false; cover = 0.0; structure_hp = 10 }
            water      = [ordered]@{ class = 'liquid'; color = '#2f6f8f'; occluder = $false; cover = 0.0; structure_hp = 0 }
            deep_water = [ordered]@{ class = 'liquid'; color = '#1d4f6b'; occluder = $false; cover = 0.0; structure_hp = 0 }
            tree       = [ordered]@{ class = 'solid'; color = '#2f5d2f'; occluder = $true; cover = 0.5; structure_hp = 120; height = 0.0 }
            rock       = [ordered]@{ class = 'solid'; color = '#7a7a7a'; occluder = $true; cover = 0.6; structure_hp = 90; height = 2.0 }
        }
        Liquids   = @('water', 'deep_water')
    }
    $map.Floor = New-Grid $map.Width $map.Height 'deep_water'
    $map.Solid = New-Grid $map.Width $map.Height $null
    $map.PathMask = New-Object 'bool[]' ($map.Width * $map.Height)

    # 1) 陆地：出生小岛 → 主岛（两瓣）→ 东岛（Boss 区）→ 南小岛。
    $land = New-Object 'bool[]' ($map.Width * $map.Height)
    $ellipses = @(
        @(14.0, 13.0, 9.0, 7.0),   # 出生小岛
        @(45.0, 26.0, 21.0, 12.0), # 主岛
        @(52.0, 35.0, 10.0, 6.0),  # 主岛南瓣
        @(75.0, 28.0, 13.0, 10.0), # 东岛（Boss）
        @(32.0, 45.0, 7.0, 4.0)    # 南小岛
    )
    foreach ($ellipse in $ellipses) {
        for ($y = 0; $y -lt $map.Height; $y++) {
            for ($x = 0; $x -lt $map.Width; $x++) {
                $dx = ($x - $ellipse[0]) / $ellipse[2]
                $dy = ($y - $ellipse[1]) / $ellipse[3]
                if ($dx * $dx + $dy * $dy -le 1.0) { $land[$y * $map.Width + $x] = $true }
            }
        }
    }
    # 2) 陆桥：出生岛→主岛（跨过浅水）、主岛→南小岛。
    foreach ($bridge in @(@(22, 12, 38, 16), @(30, 34, 34, 42))) {
        for ($y = $bridge[1]; $y -le $bridge[3]; $y++) {
            for ($x = $bridge[0]; $x -le $bridge[2]; $x++) {
                if (Test-InBounds $map $x $y) { $land[$y * $map.Width + $x] = $true }
            }
        }
    }

    # 3) 浅水环：离陆地 2 格以内是浅水，其余深水；陆地本身按「贴水岸」铺泥地。
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if ($land[$i]) { continue }
            $nearLand = $false
            for ($dy = -2; $dy -le 2 -and -not $nearLand; $dy++) {
                for ($dx = -2; $dx -le 2; $dx++) {
                    $nx = $x + $dx; $ny = $y + $dy
                    if ((Test-InBounds $map $nx $ny) -and $land[$ny * $map.Width + $nx]) { $nearLand = $true; break }
                }
            }
            $map.Floor[$i] = if ($nearLand) { 'water' } else { 'deep_water' }
        }
    }
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if (-not $land[$i]) { continue }
            $nearWater = $false
            for ($dy = -1; $dy -le 1 -and -not $nearWater; $dy++) {
                for ($dx = -1; $dx -le 1; $dx++) {
                    $nx = $x + $dx; $ny = $y + $dy
                    if (-not (Test-InBounds $map $nx $ny)) { continue }
                    if (-not $land[$ny * $map.Width + $nx]) { $nearWater = $true; break }
                }
            }
            $map.Floor[$i] = if ($nearWater) { 'dirt' } else { 'grass' }
        }
    }

    # 4) 岛内小径：出生点 → 陆桥 → 主岛中央 → 东岛 Boss 区。
    Add-PathRect $map 12 12 26 14 'dirt'
    Add-PathRect $map 26 13 34 16 'dirt'
    Add-PathRect $map 34 15 44 27 'dirt'
    Add-PathRect $map 44 26 62 28 'dirt'
    Add-PathRect $map 62 27 68 29 'dirt'
    Add-PathRect $map 31 34 34 43 'dirt'

    # 5) 树/岩石：只在内陆放，稀疏；避开小径、出生点 4 格内与 Boss 空地。
    $arenaCx = 75.0; $arenaCy = 28.0; $arenaRx = 8.0; $arenaRy = 7.0
    for ($y = 1; $y -lt $map.Height - 1; $y++) {
        for ($x = 1; $x -lt $map.Width - 1; $x++) {
            $i = $y * $map.Width + $x
            if (-not $land[$i]) { continue }
            if ($map.PathMask[$i]) { continue }
            if ([math]::Abs($x - 14) -le 4 -and [math]::Abs($y - 13) -le 4) { continue }
            $adx = ($x - $arenaCx) / ($arenaRx + 2.0)
            $ady = ($y - $arenaCy) / ($arenaRy + 2.0)
            if ($adx * $adx + $ady * $ady -le 1.0) { continue }
            $nearPath = $false
            for ($dy = -1; $dy -le 1 -and -not $nearPath; $dy++) {
                for ($dx = -1; $dx -le 1; $dx++) {
                    $nx = $x + $dx; $ny = $y + $dy
                    if ((Test-InBounds $map $nx $ny) -and $map.PathMask[$ny * $map.Width + $nx]) { $nearPath = $true; break }
                }
            }
            if ($nearPath) { continue }
            $cluster = Get-ValueNoise $x $y 6 302
            $single = Get-ValueNoise $x $y 2 303
            if ($cluster -gt 0.80 -or $single -gt 0.96) { $map.Solid[$i] = 'tree' }
            elseif ($cluster -gt 0.76 -or $single -gt 0.94) { $map.Solid[$i] = 'rock' }
        }
    }

    # 6) Boss 空地：东岛中央开阔区 + 岩石环（西/北/南入口）+ 四根掩体石柱。
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $dx = ($x - $arenaCx) / $arenaRx
            $dy = ($y - $arenaCy) / $arenaRy
            $d = [math]::Sqrt($dx * $dx + $dy * $dy)
            if ($d -lt 0.92 -or $d -gt 1.14) { continue }
            $angle = [math]::Atan2($y - $arenaCy, $x - $arenaCx)
            $gap = $false
            foreach ($gate in @([math]::PI, (-[math]::PI / 2), ([math]::PI / 2))) {
                $delta = [math]::Abs([math]::Atan2([math]::Sin($angle - $gate), [math]::Cos($angle - $gate)))
                if ($delta -lt 0.32) { $gap = $true }
            }
            if ($gap) { continue }
            if ($map.PathMask[$y * $map.Width + $x]) { continue }
            if (($x + $y) % 2 -eq 0) { Set-SolidAt $map $x $y 'rock' } else { Set-SolidAt $map $x $y 'tree' }
        }
    }
    foreach ($pillar in @(@(71, 25), @(79, 25), @(71, 31), @(79, 31))) {
        Set-SolidAt $map $pillar[0] $pillar[1] 'rock'
    }

    Repair-Connectivity $map 14 13
    return $map
}

# ---------------------------------------------------------------------------
# 资产序列化（与现有 .voxel.scn.json 同构；同输入 → 同字节）
# ---------------------------------------------------------------------------

function ConvertTo-VoxelJson($map) {
    $cells = [System.Collections.Generic.List[object]]::new()
    for ($y = 0; $y -lt $map.Height; $y++) {
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            if ($null -ne $map.Solid[$i]) { continue }
            $cells.Add([ordered]@{ pos = @($x, $y); material = $map.Floor[$i] })
        }
    }

    # 同材质的连续横向格合并成一个矩形 volume；输出顺序固定（y 外层，x 内层）。
    $volumes = [System.Collections.Generic.List[object]]::new()
    for ($y = 0; $y -lt $map.Height; $y++) {
        $x = 0
        while ($x -lt $map.Width) {
            $material = $map.Solid[$y * $map.Width + $x]
            if ($null -eq $material) { $x++; continue }
            $start = $x
            while ($x -lt $map.Width -and $map.Solid[$y * $map.Width + $x] -eq $material) { $x++ }
            $volumes.Add([ordered]@{
                origin = @($start, $y)
                size   = @(($x - $start), 1)
                material = $material
            })
        }
    }

    $document = [ordered]@{
        meta   = [ordered]@{ id = $map.Id }
        scenes = @(
            [ordered]@{ shape = 'chunk' },
            [ordered]@{ origin = @(0, 0) },
            [ordered]@{ size = @($map.Width, $map.Height) },
            [ordered]@{ materials = $map.Materials },
            [ordered]@{ cells = $cells.ToArray() },
            [ordered]@{ volumes = $volumes.ToArray() }
        )
    }
    $json = $document | ConvertTo-Json -Depth 20
    # 统一 LF：Git 与现有文件都是 LF，避免 Windows 默认 CRLF 造成假 diff。
    $json = $json -replace "`r`n", "`n"
    return $json
}

function Write-Utf8Lf([string]$path, [string]$text) {
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($path, $text, $encoding)
}

# ---------------------------------------------------------------------------
# 场景坐标校验（坐标仍由场景 JSON 手写，密度另单调整）
# ---------------------------------------------------------------------------

function Get-SceneAnchors([string]$id) {
    $path = Join-Path $SceneDir ("{0}.scene.scn.json" -f $id)
    if (-not (Test-Path -LiteralPath $path)) { throw "场景文件缺失：$path" }
    $scene = Get-Content -LiteralPath $path -Raw -Encoding utf8 | ConvertFrom-Json
    if ($scene.scenes[0].voxel -ne $id) {
        throw ("{0}: voxel 字段是 {1}，应指向同名地图" -f $id, $scene.scenes[0].voxel)
    }
    $anchors = [System.Collections.Generic.List[object]]::new()
    $player = $scene.scenes[1].player
    $anchors.Add([ordered]@{ label = 'player'; x = [int]$player.at[0]; y = [int]$player.at[1]; boss = $false })
    $waveIndex = 0
    foreach ($wave in $scene.scenes[2].waves) {
        foreach ($enemy in $wave.enemies) {
            # 场景 JSON 里非 Boss 不写 `boss` 字段，StrictMode 下直接读会抛错。
            $isBoss = $null -ne $enemy.PSObject.Properties['boss'] -and [bool]$enemy.boss
            $anchors.Add([ordered]@{
                label = ("wave {0} {1}" -f ($waveIndex + 1), $enemy.npc)
                x     = [int]$enemy.at[0]
                y     = [int]$enemy.at[1]
                boss  = $isBoss
            })
        }
        $waveIndex++
    }
    return $anchors
}

function Assert-SceneAnchors($map) {
    $anchors = Get-SceneAnchors $map.Id
    $player = $anchors[0]
    foreach ($anchor in $anchors) {
        if (-not (Test-InBounds $map $anchor.x $anchor.y)) {
            throw ("{0}: {1} 坐标 ({2},{3}) 越界（地图 {4}×{5}）" -f $map.Id, $anchor.label, $anchor.x, $anchor.y, $map.Width, $map.Height)
        }
        if (-not (Test-Walkable $map $anchor.x $anchor.y)) {
            throw ("{0}: {1} 坐标 ({2},{3}) 不在可走格" -f $map.Id, $anchor.label, $anchor.x, $anchor.y)
        }
    }
    $seen = Get-Reachable $map $player.x $player.y
    foreach ($anchor in $anchors) {
        if (-not $seen[$anchor.y * $map.Width + $anchor.x]) {
            throw ("{0}: {1} 坐标 ({2},{3}) 与出生点不连通" -f $map.Id, $anchor.label, $anchor.x, $anchor.y)
        }
    }
    # Boss 区必须开阔：Boss 出生点 5×5 全部可走。
    $boss = $anchors | Where-Object { $_.boss } | Select-Object -First 1
    if ($null -eq $boss) { throw ("{0}: 场景缺少 Boss 标记" -f $map.Id) }
    for ($dy = -2; $dy -le 2; $dy++) {
        for ($dx = -2; $dx -le 2; $dx++) {
            if (-not (Test-Walkable $map ($boss.x + $dx) ($boss.y + $dy))) {
                throw ("{0}: Boss 区不够开阔，({1},{2}) 不可走" -f $map.Id, ($boss.x + $dx), ($boss.y + $dy))
            }
        }
    }
}

function Show-Preview($map) {
    Write-Host ""
    Write-Host ("== {0} {1}×{2}" -f $map.Id, $map.Width, $map.Height)
    for ($y = $map.Height - 1; $y -ge 0; $y--) {
        $line = New-Object System.Text.StringBuilder
        for ($x = 0; $x -lt $map.Width; $x++) {
            $i = $y * $map.Width + $x
            $solid = $map.Solid[$i]
            $ch = if ($null -eq $solid) {
                switch ($map.Floor[$i]) {
                    'water' { '~' }
                    'deep_water' { '#' }
                    'dirt' { 'd' }
                    'dry_grass' { ',' }
                    default { '.' }
                }
            } elseif ($solid -eq 'rock') { 'R' } else { 'T' }
            [void]$line.Append($ch)
        }
        Write-Host ("{0,2} {1}" -f $y, $line.ToString())
    }
    Write-Host ("   " + ('0123456789' * 9))
}

# ---------------------------------------------------------------------------
# 主流程
# ---------------------------------------------------------------------------

$maps = @((New-ForestMap), (New-IslandMap))
$failed = $false

foreach ($map in $maps) {
    $json = ConvertTo-VoxelJson $map
    $generatedHash = [System.BitConverter]::ToString(
        [System.Security.Cryptography.SHA256]::HashData([System.Text.Encoding]::UTF8.GetBytes($json))
    ).Replace('-', '')

    if ($Preview) { Show-Preview $map }

    $path = Join-Path $OutputDir ("{0}.voxel.scn.json" -f $map.Id)
    if ($Check) {
        if (-not (Test-Path -LiteralPath $path)) {
            Write-Host ("FAIL {0}: 文件不存在（{1}）" -f $map.Id, $path)
            $failed = $true
            continue
        }
        $onDisk = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
        if ($onDisk -ne $generatedHash) {
            Write-Host ("FAIL {0}: 磁盘 {1} ≠ 生成 {2}" -f $map.Id, $onDisk.Substring(0, 16), $generatedHash.Substring(0, 16))
            $failed = $true
        } else {
            Write-Host ("PASS {0}: {1}" -f $map.Id, $onDisk.Substring(0, 16))
        }
    } else {
        Write-Utf8Lf $path $json
        Write-Host ("WROTE {0}: {1}×{2}, {3} chars, SHA-256 {4}" -f $map.Id, $map.Width, $map.Height, $json.Length, $generatedHash.Substring(0, 16))
    }

    try {
        Assert-SceneAnchors $map
        Write-Host ("PASS {0}: 场景出生/波次坐标可走、连通、Boss 区开阔" -f $map.Id)
    } catch {
        Write-Host ("FAIL {0}: {1}" -f $map.Id, $_.Exception.Message)
        $failed = $true
    }
}

if ($failed) { exit 1 }
Write-Host "OK"
