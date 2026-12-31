<#
Копия и возврат драйверов геймпада.

  powershell -ExecutionPolicy Bypass -File scripts\drivers.ps1 backup
  powershell -ExecutionPolicy Bypass -File scripts\drivers.ps1 restore

backup  сохраняет нынешние драйверы в driver-backup\<дата>, ничего не меняя,
        и просит Windows создать точку восстановления.
restore удаляет только драйверы Nefarius, которых не было в копии, и
        возвращает DualShock 3 на сохранённый драйвер.

Запускать от имени администратора.
#>
param(
    [Parameter(Position = 0)]
    [ValidateSet('backup', 'restore')]
    [string]$Action,

    # Для restore: папка копии. По умолчанию берётся самая новая.
    [string]$Backup
)

$ErrorActionPreference = 'Stop'

$BackupRoot = Join-Path (Split-Path $PSScriptRoot) 'driver-backup'
$ControllerId = 'USB\VID_054C&PID_0268*'
$RelatedProviders = 'MotioninJoy|Scarlet|Nefarius|ViGEm'
$NewProviders = 'Nefarius'
$RebootNeeded = 3010

function Assert-Admin {
    $user = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    if (-not $user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Откройте PowerShell от имени администратора и запустите команду ещё раз.'
    }
}

# Подключённые DualShock 3 и драйвер каждого.
function Get-Controllers {
    foreach ($device in @(Get-CimInstance Win32_PnPSignedDriver)) {
        if ($device.DeviceID -like $ControllerId) {
            [pscustomobject]@{
                Id       = $device.DeviceID
                Inf      = $device.InfName
                Provider = $device.DriverProviderName
                Version  = $device.DriverVersion
            }
        }
    }
}

# Драйверы сторонних поставщиков, которые относятся к геймпадам.
function Get-RelatedPackages($Controllers) {
    $used = @($Controllers | ForEach-Object { $_.Inf })
    foreach ($driver in @(Get-WindowsDriver -Online)) {
        if ($driver.ProviderName -match $RelatedProviders -or $used -contains $driver.Driver) {
            [pscustomobject]@{
                Inf      = $driver.Driver
                Original = ($driver.OriginalFileName -split '[\\/]')[-1]
                Provider = $driver.ProviderName
                Version  = [string]$driver.Version
            }
        }
    }
}

function Test-SamePackage($A, $B) {
    $A.Original -eq $B.Original -and $A.Provider -eq $B.Provider -and $A.Version -eq $B.Version
}

function Test-SameDriver($A, $B) {
    $A.Provider -eq $B.Provider -and $A.Version -eq $B.Version
}

# Запускает pnputil. Возвращает $true, если нужна перезагрузка.
function Invoke-PnpUtil([string[]]$Arguments) {
    pnputil.exe $Arguments | Out-Host
    if ($LASTEXITCODE -notin 0, $RebootNeeded) {
        throw "pnputil $($Arguments -join ' ') завершился с кодом $LASTEXITCODE"
    }
    $LASTEXITCODE -eq $RebootNeeded
}

function New-RestorePoint {
    # Windows молча пропускает точку, если за сутки уже была другая,
    # поэтому результат проверяется по списку.
    try {
        $name = "ds3-app $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
        Checkpoint-Computer -Description $name -RestorePointType DEVICE_DRIVER_INSTALL
        [bool](Get-ComputerRestorePoint | Where-Object { $_.Description -eq $name })
    }
    catch {
        Write-Warning $_.Exception.Message
        $false
    }
}

function Backup-Drivers {
    $controllers = @(Get-Controllers)
    if (-not $controllers) {
        throw 'DualShock 3 не найден. Подключите его проводом: копия должна запомнить его драйвер.'
    }
    $packages = @(Get-RelatedPackages $controllers)
    foreach ($controller in $controllers) {
        if ($controller.Inf -like 'oem*' -and $packages.Inf -notcontains $controller.Inf) {
            throw "Драйвер геймпада $($controller.Inf) не найден в хранилище Windows. Копия не создана."
        }
    }

    $folder = Join-Path $BackupRoot (Get-Date -Format 'yyyy-MM-dd_HH-mm-ss')
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    $hashes = @()
    foreach ($package in $packages) {
        $target = Join-Path $folder $package.Inf
        New-Item -ItemType Directory -Path $target | Out-Null
        Invoke-PnpUtil '/export-driver', $package.Inf, $target | Out-Null
        if (-not (Test-Path -LiteralPath (Join-Path $target $package.Original))) {
            throw "Драйвер $($package.Inf) ($($package.Provider)) не сохранился."
        }
        foreach ($file in @(Get-ChildItem -LiteralPath $target -Recurse -File)) {
            $hashes += [pscustomobject]@{
                File   = $file.FullName.Substring($folder.Length + 1)
                Sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
            }
        }
    }

    # Пишется последним: папка без backup.json считается неполной копией.
    [pscustomobject]@{ Controllers = $controllers; Packages = $packages; Files = $hashes } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath (Join-Path $folder 'backup.json') -Encoding UTF8

    Write-Host "`nКопия готова: $folder"
    foreach ($package in $packages) {
        Write-Host "  $($package.Provider) $($package.Version) ($($package.Original))"
    }
    if (New-RestorePoint) {
        Write-Host 'Точка восстановления Windows создана.'
    }
    else {
        Write-Warning 'Точка восстановления не создана (защита системы выключена или точка уже была сегодня). Копия драйверов от этого не зависит.'
    }
}

function Read-Backup {
    $folder = $Backup
    if (-not $folder) {
        $folder = Get-ChildItem -LiteralPath $BackupRoot -Directory -ErrorAction SilentlyContinue |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'backup.json') } |
            Sort-Object Name | Select-Object -Last 1 -ExpandProperty FullName
    }
    if (-not $folder) { throw "Копия не найдена в $BackupRoot." }

    $folder = (Resolve-Path -LiteralPath $folder).ProviderPath
    $saved = Get-Content -LiteralPath (Join-Path $folder 'backup.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($file in $saved.Files) {
        $path = Join-Path $folder $file.File
        if (-not (Test-Path -LiteralPath $path) -or
            (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $file.Sha256) {
            throw "Файл копии пропал или изменён: $path. Ничего не тронуто."
        }
    }
    $saved | Add-Member -NotePropertyName Folder -NotePropertyValue $folder -PassThru
}

# Геймпады, у которых сейчас не тот драйвер, что в копии.
function Get-Mismatched($Saved) {
    $now = @(Get-Controllers)
    foreach ($old in $Saved.Controllers) {
        $same = $now | Where-Object { $_.Id -eq $old.Id -and (Test-SameDriver $_ $old) }
        if (-not $same) { $old }
    }
}

function Restore-Drivers {
    $saved = Read-Backup
    $installed = @(Get-RelatedPackages @(Get-Controllers))
    $extra = @($installed | Where-Object {
            $package = $_
            $package.Provider -match $NewProviders -and
            -not ($saved.Packages | Where-Object { Test-SamePackage $_ $package })
        })
    $missing = @($saved.Packages | Where-Object {
            $package = $_
            -not ($installed | Where-Object { Test-SamePackage $_ $package })
        })

    Write-Host "Копия: $($saved.Folder)"
    Write-Host "Будет удалено: $(if ($extra) { ($extra | ForEach-Object { "$($_.Original) $($_.Version)" }) -join ', ' } else { 'ничего' })"
    Write-Host "Будет добавлено из копии: $(if ($missing) { ($missing | ForEach-Object { "$($_.Original) $($_.Version)" }) -join ', ' } else { 'ничего' })"
    if ((Read-Host 'Продолжить? (y/n)') -ne 'y') {
        Write-Host 'Отменено, ничего не изменено.'
        return
    }

    $reboot = $false
    # Сначала вернуть старые, чтобы Windows было на что переключиться.
    foreach ($package in $missing) {
        $inf = Join-Path (Join-Path $saved.Folder $package.Inf) $package.Original
        if (Invoke-PnpUtil '/add-driver', $inf) { $reboot = $true }
    }
    foreach ($package in $extra) {
        if (Invoke-PnpUtil '/delete-driver', $package.Inf, '/uninstall') { $reboot = $true }
    }
    if (Invoke-PnpUtil '/scan-devices') { $reboot = $true }
    Start-Sleep -Seconds 5

    # Если Windows не переключилась сама, забыть устройство и найти его заново.
    $wrong = @(Get-Mismatched $saved)
    $connected = @(Get-Controllers)
    foreach ($device in $wrong) {
        if ($connected.Id -contains $device.Id) {
            if (Invoke-PnpUtil '/remove-device', $device.Id) { $reboot = $true }
        }
    }
    if ($wrong) {
        if (Invoke-PnpUtil '/scan-devices') { $reboot = $true }
        Start-Sleep -Seconds 5
        $wrong = @(Get-Mismatched $saved)
    }

    if (-not $wrong) {
        Write-Host "`nГотово: DualShock 3 снова на прежнем драйвере ($($saved.Controllers[0].Provider) $($saved.Controllers[0].Version))."
    }
    else {
        Write-Warning 'Прежний драйвер пока не подхватился. Переподключите геймпад в тот же порт USB и запустите restore ещё раз. Если не поможет, используйте точку восстановления Windows.'
    }
    if ($reboot) { Write-Warning 'Windows просит перезагрузку.' }
}

# При подключении через точку (тесты) ничего не запускается.
if ($MyInvocation.InvocationName -ne '.') {
    if (-not $Action) { throw 'Укажите действие: backup или restore.' }
    Assert-Admin
    if ($Action -eq 'backup') { Backup-Drivers } else { Restore-Drivers }
}
