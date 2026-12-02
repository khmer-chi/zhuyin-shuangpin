# 注音雙拼 Windows installer / uninstaller.
# Run from the package folder (made by windows/package.sh) in an elevated PowerShell:
#   powershell -ExecutionPolicy Bypass -File .\install.ps1            # install / update
#   powershell -ExecutionPolicy Bypass -File .\install.ps1 -Uninstall  # remove
#Requires -RunAsAdministrator
param([switch]$Uninstall)

$ErrorActionPreference = 'Stop'
$Src = $PSScriptRoot
$Dest = Join-Path $env:ProgramW6432 'ZhuyinShuangpin'
$Clsid = '{6ECEEF17-1DCF-4624-9BBA-EDDE87CA8ED8}'
$ProfileGuid = '{89030A7F-FB50-43B9-AEF0-2516E6576EE1}'
$Tip = "0404:$Clsid$ProfileGuid"
$Native = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$Regsvr64 = Join-Path $env:windir 'System32\regsvr32.exe'
$Regsvr32 = Join-Path $env:windir 'SysWOW64\regsvr32.exe'

function Invoke-Regsvr($exe, $dll, [switch]$Remove) {
    if (-not (Test-Path $dll)) { return }
    $argList = @('/s')
    if ($Remove) { $argList += '/u' }
    $argList += "`"$dll`""
    $p = Start-Process $exe -ArgumentList $argList -Wait -PassThru
    if ($p.ExitCode -ne 0 -and -not $Remove) { throw "regsvr32 failed ($($p.ExitCode)) for $dll" }
}

function Set-KeyboardInList([bool]$Add) {
    # add / remove the keyboard in the current user's 中文(台灣) language
    try {
        $list = Get-WinUserLanguageList
        $zh = $list | Where-Object { $_.LanguageTag -eq 'zh-Hant-TW' }
        if ($Add) {
            if (-not $zh) { $list.Add('zh-Hant-TW'); $zh = $list | Where-Object { $_.LanguageTag -eq 'zh-Hant-TW' } }
            if ($zh.InputMethodTips -notcontains $Tip) { $zh.InputMethodTips.Add($Tip) }
        } elseif ($zh) {
            [void]$zh.InputMethodTips.Remove($Tip)
        }
        Set-WinUserLanguageList $list -Force
    } catch {
        Write-Warning "Could not update the language list automatically: $_"
    }
}

function Move-Aside($path) {
    # a DLL loaded by running apps cannot be overwritten or deleted, but it can be renamed
    if (Test-Path $path) {
        $old = "$path.old-$([DateTime]::Now.Ticks)"
        Rename-Item $path $old
        Remove-Item $old -ErrorAction SilentlyContinue
    }
}

if ($Uninstall) {
    Set-KeyboardInList $false
    Invoke-Regsvr $Regsvr64 (Join-Path $Dest "$Native\zhuyin_shuangpin.dll") -Remove
    Invoke-Regsvr $Regsvr32 (Join-Path $Dest 'x86\zhuyin_shuangpin.dll') -Remove
    Get-ChildItem $Dest -Recurse -Filter *.dll -ErrorAction SilentlyContinue | ForEach-Object { Move-Aside $_.FullName }
    Remove-Item $Dest -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host '已移除注音雙拼。若有檔案仍被使用，登出再登入後可手動刪除' $Dest
    Write-Host "你的學習詞庫保留在 $env:APPDATA\ZhuyinShuangpin"
    return
}

foreach ($dir in @($Native, 'x86', 'data')) { New-Item -ItemType Directory -Force (Join-Path $Dest $dir) | Out-Null }
foreach ($arch in @($Native, 'x86')) {
    $from = Join-Path $Src "$arch\zhuyin_shuangpin.dll"
    if (-not (Test-Path $from)) { if ($arch -eq $Native) { throw "missing $from" } else { continue } }
    $to = Join-Path $Dest "$arch\zhuyin_shuangpin.dll"
    Move-Aside $to
    Copy-Item $from $to
}
Copy-Item (Join-Path $Src 'zhuyin.ico') $Dest -Force
if (Test-Path (Join-Path $Src 'data\dict.bin')) {
    foreach ($f in Get-ChildItem (Join-Path $Src 'data') -Filter *.bin) {
        Move-Aside (Join-Path $Dest "data\$($f.Name)")
        Copy-Item $f.FullName (Join-Path $Dest 'data')
    }
} else {
    Write-Warning 'data\dict.bin 不在安裝包裡：只會有很小的示範詞庫'
}

Invoke-Regsvr $Regsvr64 (Join-Path $Dest "$Native\zhuyin_shuangpin.dll")
Invoke-Regsvr $Regsvr32 (Join-Path $Dest 'x86\zhuyin_shuangpin.dll')
Set-KeyboardInList $true

Write-Host '注音雙拼 已安裝。用 Win+空白鍵 切換到「注音雙拼」；工作列的 中/英 按鈕右鍵可換鍵位方案。'
Write-Host '已開著的程式需要重新開啟才會載入新版本。'
