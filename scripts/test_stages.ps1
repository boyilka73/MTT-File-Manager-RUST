<#
.SYNOPSIS
    Проверка всех этапов форка MTT File Manager (`TASKS.md`).

.DESCRIPTION
    Скрипт читает `TASKS.md`, определяет завершённые этапы (`[x]`) и прогоняет
    для них проверки: юнит-тесты профильного крейта, наличие обязательных файлов,
    компиляцию всей рабочей области и (по умолчанию) сборку итогового `.exe`.

    Логи каждого шага кладутся в `target\stage-check\*.log`, консоль остаётся
    короткой: одна строка на этап и итоговая таблица.

.EXAMPLE
    .\scripts\test_stages.ps1
    .\scripts\test_stages.ps1 -Stages 1,2,3
    .\scripts\test_stages.ps1 -SkipBuild
    .\scripts\test_stages.ps1 -SkipBuild -SkipExeImports
#>
param(
    [int[]]$Stages,
    [switch]$SkipBuild,
    [switch]$SkipExeImports
)

# cargo пишет прогресс в stderr; при 'Stop' PowerShell 5.1 считает это исключением.
$ErrorActionPreference = 'Continue'
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\Program Files\GitHub CLI;" + $env:PATH
Push-Location (Join-Path $PSScriptRoot '..')

$root = (Get-Location).Path
$logDir = Join-Path $root 'target\stage-check'
New-Item -ItemType Directory -Force $logDir | Out-Null

# --- Каталог проверок по этапам ------------------------------------------------
# Tests  — пакеты, чьи тесты доказывают этап.
# Files  — обязательные артефакты этапа.
$catalog = @(
    @{ Stage = 0; Name = 'Init & workspace refactor'; Tests = @(); Files = @('Cargo.toml', 'Cargo.lock', '.cargo/config.toml') }
    @{ Stage = 1; Name = 'Plugin contract (WIT / WASI 0.3)'; Tests = @('mtt-plugin-host'); Files = @('wit/explorer.wit', 'crates/plugin_host/src/lib.rs') }
    @{ Stage = 2; Name = 'Polyglot config & Vim navigation'; Tests = @('mtt-config-vim'); Files = @('crates/config_vim/src/lib.rs', 'crates/config_vim/src/cue.rs', 'crates/config_vim/src/vim.rs') }
    @{ Stage = 3; Name = 'Quadro-View, springs, colors, themes'; Tests = @('mtt-workspace-ui'); Files = @('crates/workspace_ui/src/layout.rs', 'crates/workspace_ui/src/spring.rs', 'crates/workspace_ui/src/color_rules.rs', 'crates/workspace_ui/src/theme.rs', 'src/app/workspace_state.rs', 'src/ui/app/panels/content/quadro.rs', 'src/ui/components/color_filter_settings.rs', 'src/ui/components/theme_settings.rs') }
    @{ Stage = 4; Name = 'Plugin host runtime & Studio'; Tests = @(); Files = @('crates/plugin_host/src/lib.rs') }
    @{ Stage = 5; Name = 'VFS, archives & encryption'; Tests = @('mtt-vfs'); Files = @('crates/vfs/src/lib.rs') }
    @{ Stage = 6; Name = 'Semantic search (mnestic + redb)'; Tests = @('mtt-semantic-search'); Files = @('crates/semantic_search/src/lib.rs') }
    @{ Stage = 7; Name = 'Windows integration'; Tests = @('mtt-win-shell'); Files = @('crates/win_shell/src/lib.rs') }
    @{ Stage = 8; Name = 'Release & packaging'; Tests = @(); Files = @('Cargo.toml') }
)

# --- Какие этапы отмечены завершёнными в TASKS.md ------------------------------
$done = @{}
$tasks = Join-Path $root 'TASKS.md'
if (Test-Path $tasks) {
    foreach ($line in Get-Content $tasks -Encoding UTF8) {
        $m = [regex]::Match($line, '^\s*-\s*\[(?<mark>[ xX])\]\s*\*\*Этап\s+(?<n>\d+)')
        if ($m.Success -and $m.Groups['mark'].Value -ne ' ') {
            $done[[int]$m.Groups['n'].Value] = $true
        }
    }
} else {
    Write-Host 'TASKS.md не найден — проверяются все этапы каталога' -ForegroundColor Yellow
    foreach ($entry in $catalog) { $done[$entry.Stage] = $true }
}

$selected = if ($Stages) { $Stages } else { @($catalog | ForEach-Object { $_.Stage }) }

# --- Помощники -----------------------------------------------------------------
function Invoke-Cargo {
    param([string]$Slug, [string[]]$CargoArgs)
    $log = Join-Path $logDir ("{0}.log" -f $Slug)
    & cargo @CargoArgs *> $log
    $code = $LASTEXITCODE
    $errors = Select-String -Path $log -Pattern '(?m)^error(\[|:)' -AllMatches
    if ($code -ne 0 -or $errors) {
        Write-Host "    FAIL ($code): $log" -ForegroundColor Red
        $errors | Select-Object -First 8 | ForEach-Object { Write-Host "      $($_.Line)" }
        return @{ Ok = $false; Log = $log }
    }
    $result = @{ Ok = $true; Log = $log; Passed = 0; Failed = 0; TestLine = $null; Finished = $null }
    $lines = Select-String -Path $log -Pattern 'test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed'
    foreach ($line in $lines) {
        $result.Passed += [int]$line.Matches[0].Groups[1].Value
        $result.Failed += [int]$line.Matches[0].Groups[2].Value
    }
    if ($lines) {
        $result.TestLine = "{0} passed, {1} failed" -f $result.Passed, $result.Failed
        if ($result.Failed -gt 0) {
            Write-Host "    FAIL: $($result.TestLine) — $log" -ForegroundColor Red
            return @{ Ok = $false; Log = $log }
        }
    }
    $fin = Select-String -Path $log -Pattern 'Finished' | Select-Object -Last 1
    if ($fin) { $result.Finished = $fin.Line.Trim() }
    return $result
}

$results = New-Object System.Collections.Generic.List[object]

# --- 1. Проверки по каждому отмеченному этапу ----------------------------------
foreach ($stage in $selected | Sort-Object) {
    $entry = $catalog | Where-Object { $_.Stage -eq $stage } | Select-Object -First 1
    if (-not $entry) { continue }
    $label = "Этап $stage — $($entry.Name)"

    if (-not $done.ContainsKey($stage)) {
        Write-Host "==> $label" -ForegroundColor DarkYellow
        Write-Host '    пропуск: в TASKS.md этап ещё не отмечен [x]' -ForegroundColor DarkYellow
        $results.Add([pscustomobject]@{ Stage = $stage; Name = $entry.Name; State = 'not done'; Detail = 'нет отметки [x]' })
        continue
    }

    Write-Host "==> $label" -ForegroundColor Cyan
    $ok = $true
    $detail = @()

    $missing = @($entry.Files | Where-Object { -not (Test-Path (Join-Path $root $_)) })
    if ($missing.Count -gt 0) {
        $ok = $false
        $detail += "нет файлов: $($missing -join ', ')"
        Write-Host "    FAIL: нет файлов: $($missing -join ', ')" -ForegroundColor Red
    } else {
        $detail += "файлы: $($entry.Files.Count)/$($entry.Files.Count)"
    }

    foreach ($package in $entry.Tests) {
        $run = Invoke-Cargo -Slug ("stage{0}-{1}" -f $stage, $package) -CargoArgs @('test', '-p', $package)
        if (-not $run.Ok) {
            $ok = $false
            $detail += "${package}: FAIL"
        } elseif ($run.TestLine) {
            $detail += "${package}: $($run.TestLine)"
            Write-Host "    $package — $($run.TestLine)" -ForegroundColor Green
        } else {
            $detail += "${package}: ok (0 тестов)"
            Write-Host "    $package — 0 тестов, стоит добавить покрытие" -ForegroundColor DarkYellow
        }
    }

    $state = if ($ok) { 'ok' } else { 'FAIL' }
    $color = if ($ok) { 'Green' } else { 'Red' }
    Write-Host "    итог: $state" -ForegroundColor $color
    $results.Add([pscustomobject]@{ Stage = $stage; Name = $entry.Name; State = $state; Detail = ($detail -join '; ') })
}

# --- 2. Общая компиляция всей рабочей области ----------------------------------
Write-Host '==> cargo check --workspace --all-targets' -ForegroundColor Cyan
$workspaceCheck = Invoke-Cargo -Slug 'workspace-check' -CargoArgs @('check', '--workspace', '--all-targets')
if ($workspaceCheck.Ok) {
    Write-Host "    $($workspaceCheck.Finished)" -ForegroundColor Green
} else {
    Write-Host '    вся рабочая область не компилируется' -ForegroundColor Red
}

# --- 3. Сборка итогового бинарника ---------------------------------------------
$exe = Join-Path $root 'target\debug\mtt-file-manager.exe'
if ($SkipBuild) {
    Write-Host '==> build: пропущено (-SkipBuild)' -ForegroundColor DarkYellow
} elseif ($workspaceCheck.Ok) {
    Write-Host '==> cargo build --bin mtt-file-manager' -ForegroundColor Cyan
    $build = Invoke-Cargo -Slug 'build-bin' -CargoArgs @('build', '--bin', 'mtt-file-manager')
    if ($build.Ok) { Write-Host "    $($build.Finished)" -ForegroundColor Green }
} else {
    Write-Host '==> build: пропущено, рабочая область не компилируется' -ForegroundColor DarkYellow
}

$exeOk = Test-Path $exe
if ($exeOk) {
    $info = Get-Item $exe
    Write-Host ("==> exe: {0:N2} MB, {1:yyyy-MM-dd HH:mm:ss}" -f ($info.Length / 1MB), $info.LastWriteTime) -ForegroundColor Cyan
} else {
    Write-Host '==> exe: НЕ НАЙДЕН' -ForegroundColor Red
}

# --- 4. Импорты DLL у бинарника ------------------------------------------------
$importNote = $null
if (-not $SkipExeImports -and $exeOk) {
    $objdump = Get-Command llvm-objdump.exe -ErrorAction SilentlyContinue
    if (-not $objdump) {
        $fallback = 'C:\Program Files\LLVM\bin\llvm-objdump.exe'
        if (Test-Path $fallback) { $objdump = Get-Item $fallback }
    }
    if ($objdump) {
        $dump = & $objdump.Source -p $exe 2>&1
        $dlls = $dump | Select-String -Pattern 'DLL Name:' | ForEach-Object { ($_ -split 'DLL Name:')[1].Trim() }
        $importNote = "$($dlls.Count) импортов; libmpv-2.dll $(if ($dlls -contains 'libmpv-2.dll') { 'есть' } else { 'нет' })"
        Write-Host "    $importNote" -ForegroundColor Cyan
        if ($dlls -contains 'libmpv-2.dll' -and -not (Test-Path (Join-Path $root 'target\debug\libmpv-2.dll'))) {
            Write-Host '    внимание: libmpv-2.dll не подготовлен рядом с .exe — запуск потребует ручной раскладки' -ForegroundColor DarkYellow
        }
    } else {
        Write-Host '    llvm-objdump не найден — импорты не проверены' -ForegroundColor DarkYellow
    }
}

# --- 5. Итоговая таблица -------------------------------------------------------
Write-Host ''
Write-Host 'Этап | Состояние | Что проверено' -ForegroundColor White
foreach ($row in $results) {
    $mark = switch ($row.State) { 'ok' { 'OK' } 'FAIL' { 'FAIL' } default { '--' } }
    Write-Host ("{0,4} | {1,-5} | {2}" -f $row.Stage, $mark, $row.Detail)
}
Write-Host ''

$ok = $workspaceCheck.Ok -and $exeOk
foreach ($row in $results) { if ($row.State -eq 'FAIL') { $ok = $false } }

Pop-Location
if ($ok) {
    Write-Host "Итог: все проверенные этапы прошли. Логи: $logDir" -ForegroundColor Green
    exit 0
}
Write-Host "Итог: есть падения. Логи: $logDir" -ForegroundColor Red
exit 1
