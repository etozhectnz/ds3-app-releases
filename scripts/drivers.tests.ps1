# Проверка логики drivers.ps1 на поддельных командах Windows. Систему не трогает.
#   powershell -ExecutionPolicy Bypass -File scripts\drivers.tests.ps1
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'drivers.ps1')

$BackupRoot = Join-Path ([IO.Path]::GetTempPath()) "ds3-drivers-test-$PID"
$Pad = 'USB\VID_054C&PID_0268\5&1'
$script:Calls = @()
$script:Answer = 'y'

function New-Package($Inf, $Original, $Provider, $Version) {
    [pscustomobject]@{ Driver = $Inf; OriginalFileName = "C:\Store\$Original"; ProviderName = $Provider; Version = $Version }
}
$Mij = New-Package 'oem35.inf' 'mij.inf' 'MotioninJoy' '0.6.5.0'
$Bus = New-Package 'oem40.inf' 'vigembus.inf' 'Nefarius Software Solutions e.U.' '1.17.333.0'
$Hid = New-Package 'oem50.inf' 'dshidmini.inf' 'Nefarius Software Solutions e.U.' '3.28.0.0'
$Other = New-Package 'oem1.inf' 'audio.inf' 'Realtek' '1.0'
$script:Store = @($Mij, $Bus, $Other)

# Windows выбирает DsHidMini, если он есть, иначе MotioninJoy.
function Get-CimInstance {
    $driver = @($script:Store | Where-Object { $_.Driver -eq 'oem50.inf' }) + @($script:Store | Where-Object { $_.ProviderName -eq 'MotioninJoy' })
    if ($driver) {
        [pscustomobject]@{ DeviceID = $Pad; InfName = $driver[0].Driver; DriverProviderName = $driver[0].ProviderName; DriverVersion = $driver[0].Version }
    }
}
function Get-WindowsDriver { $script:Store }
function Start-Sleep { }
function Read-Host { $script:Answer }
function New-RestorePoint { $false }
function pnputil.exe {
    $list = @($args | ForEach-Object { $_ })
    $script:Calls += $list -join ' '
    $global:LASTEXITCODE = 0
    switch ($list[0]) {
        '/export-driver' {
            $name = ($script:Store | Where-Object { $_.Driver -eq $list[1] }).OriginalFileName.Split('\')[-1]
            Set-Content -LiteralPath (Join-Path $list[2] $name) -Value $name
        }
        '/delete-driver' { $script:Store = @($script:Store | Where-Object { $_.Driver -ne $list[1] }) }
        '/add-driver' { $script:Store += $Mij }
    }
}
function Assert($Condition, $Text) {
    if (-not $Condition) { throw "НЕ ПРОШЛО: $Text" }
    Write-Host "ok: $Text"
}

try {
    Backup-Drivers 3>$null
    $folder = (Get-ChildItem -LiteralPath $BackupRoot -Directory).FullName
    $saved = Read-Backup
    Assert (@($saved.Packages).Count -eq 2) 'в копии драйверы геймпада и нет посторонних'
    Assert ($script:Calls.Count -eq 2 -and -not ($script:Calls -match 'delete|add|remove')) 'копия ничего не меняет'

    $script:Store += $Hid
    $script:Calls = @()
    $script:Answer = 'n'
    Restore-Drivers
    Assert ($script:Calls.Count -eq 0) 'без согласия ничего не происходит'

    $script:Answer = 'y'
    Restore-Drivers
    Assert ((@($script:Store.Driver) -join ',') -eq 'oem35.inf,oem40.inf,oem1.inf') 'удалён только DsHidMini, прежний ViGEmBus на месте'
    Assert (-not (Get-Mismatched $saved)) 'геймпад вернулся на MotioninJoy'

    $script:Store = @($Bus, $Other, $Hid)
    Restore-Drivers
    Assert (-not (Get-Mismatched $saved)) 'пропавший MotioninJoy возвращён из копии'

    $script:Store += $Hid
    $script:Calls = @()
    Set-Content -LiteralPath (Join-Path $folder 'oem35.inf/mij.inf') -Value 'испорчено'
    $failed = $false
    try { Restore-Drivers } catch { $failed = $true }
    Assert ($failed -and $script:Calls.Count -eq 0) 'испорченная копия отклонена до изменений'
}
finally {
    Remove-Item -LiteralPath $BackupRoot -Recurse -Force -ErrorAction SilentlyContinue
}
