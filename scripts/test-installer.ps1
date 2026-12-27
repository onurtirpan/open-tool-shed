# Installs the app, uses it, updates it and uninstalls it, and checks every step.
# It changes the user's PATH and Claude folder on the way, so it only runs on a throwaway PC:
# a build server, a virtual machine or Windows Sandbox. Works in Windows PowerShell 5.1.
param([Parameter(Mandatory)][string]$Installer, [switch]$ThrowawayPC)

$ErrorActionPreference = 'Stop'
if (-not ($ThrowawayPC -or $env:CI)) { throw 'This changes user settings. Add -ThrowawayPC if this PC is only for testing.' }
$app = "$env:LOCALAPPDATA\Open Tool Shed"
if (Test-Path $app) { throw "Open Tool Shed is already installed in $app." }
$setup = (Resolve-Path $Installer).Path
$exe = "$app\open-tool-shed.exe"; $ots = "$app\ots.exe"
$skill = "$env:USERPROFILE\.claude\skills\open-tool-shed\SKILL.md"
$failed = 0

function Check($name, $ok) {
    if ($ok) { Write-Host "ok    $name" } else { Write-Host "FAIL  $name"; $script:failed++ }
}
function Run($file, $arguments) { (Start-Process $file $arguments -Wait -PassThru).ExitCode }
function UserPath { (Get-Item HKCU:\Environment).GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
function Invoke-Tool($request) {
    $global:OutputEncoding = [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
    $answer = $request | ConvertTo-Json -Depth 5 -Compress | & $ots run | Out-String | ConvertFrom-Json
    if (-not $answer[0].ok) { Write-Host "      $($answer[0].error) $($answer[0].detail)" }
    $answer[0]
}
# An assistant that is open keeps ots.exe running.
function Start-Assistant {
    $info = New-Object Diagnostics.ProcessStartInfo $ots, 'mcp'
    $info.UseShellExecute = $false; $info.RedirectStandardInput = $true
    [Diagnostics.Process]::Start($info)
}

Write-Host "$((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version), $env:PROCESSOR_ARCHITECTURE"
Check 'installs' ((Run $setup '/S') -eq 0 -and (Test-Path $exe) -and (Test-Path $ots))
Check 'brings all licenses' (@('LICENSE.md', 'licenses\THIRD-PARTY.md', 'licenses\SOURCE-CODE.md' | Where-Object { -not (Test-Path "$app\$_") }).Count -eq 0)
$manifest = Get-Content "$app\engines\manifest.json" -Raw | ConvertFrom-Json
$damaged = $manifest.files | Where-Object { (Get-FileHash "$app\engines\$($_.name)").Hash -ne $_.sha256 }
Check 'engines match their checksums' (-not $damaged)

# One tool per engine, in a folder with letters that break careless programs.
$work = Join-Path ([IO.Path]::GetTempPath()) "ots test $([char]0xfc)$([char]0x15f) 100%"
New-Item -ItemType Directory $work -Force | Out-Null
& "$app\engines\ffmpeg.exe" -v error -y -f lavfi -i testsrc2=s=640x360:d=3 -f lavfi -i sine=d=3 -c:v libx264 -crf 5 -c:a aac "$work\clip.mp4"
& "$app\engines\ffmpeg.exe" -v error -y -f lavfi -i testsrc2=s=640x360 -frames:v 1 "$work\picture.png"
& "$app\engines\ffmpeg.exe" -v error -y -f lavfi -i testsrc2=s=64x64 -frames:v 1 "$work\small.png"
$requests = @(
    @{ tool = 'compress-video'; files = @("$work\clip.mp4") }
    @{ tool = 'video-to-gif'; files = @("$work\clip.mp4"); options = @{ width = 160 } }
    @{ tool = 'extract-audio'; files = @("$work\clip.mp4") }
    @{ tool = 'convert-images'; files = @("$work\picture.png"); options = @{ format = 'webp' } }
    @{ tool = 'images-to-pdf'; files = @("$work\picture.png") }
    @{ tool = 'watermark-pdf'; files = @("$work\picture.pdf"); options = @{ label = 'Test' } }
    @{ tool = 'protect-pdf'; files = @("$work\picture.pdf"); options = @{ password = 'a b' } }
    @{ tool = 'pdf-to-images'; files = @("$work\picture.pdf") }
    @{ tool = 'enlarge-images'; files = @("$work\small.png") }
    @{ tool = 'searchable-pdf'; files = @("$work\picture.pdf") }
    @{ tool = 'qr-code'; text = 'https://example.com'; output_folder = $work }
    @{ tool = 'hash-files'; files = @("$work\picture.png") }
)
foreach ($request in $requests) {
    $result = Invoke-Tool $request
    $missing = @($result.files | Where-Object { $_ -and -not (Test-Path -LiteralPath $_) })
    Check $request.tool ($result.ok -and $missing.Count -eq 0)
}
foreach ($engine in 'yt-dlp.exe', 'qjs.exe') { Check "$engine starts" ((& "$app\engines\$engine" --version | Out-String).Trim() -match '^\d') }

$window = Start-Process $exe -PassThru
for ($i = 0; $i -lt 60 -and -not $window.MainWindowTitle; $i++) { Start-Sleep 1; $window.Refresh() }
Check 'opens its window' (-not $window.HasExited -and $window.MainWindowTitle -eq 'Open Tool Shed')
Start-Sleep 5
$window.CloseMainWindow() | Out-Null
Check 'closes its window' ($window.WaitForExit(15000))

# A right-click on several files starts the app once per file, all at the same moment.
1..4 | ForEach-Object { Copy-Item "$work\picture.png" "$work\file $_.png"; Start-Process $exe "`"$work\file $_.png`"" }
Start-Sleep 15
$running = @(Get-Process open-tool-shed -ErrorAction SilentlyContinue)
Check 'opens once for several files at the same time' ($running.Count -eq 1 -and $running[0].MainWindowTitle -eq 'Open Tool Shed')
$running | ForEach-Object { $_.CloseMainWindow() | Out-Null; $_.WaitForExit(15000) | Out-Null }

$pathBefore = UserPath
New-Item -ItemType Directory "$env:USERPROFILE\.claude" -Force | Out-Null
& $ots agents add claude --skill | Out-Null
& $ots path add | Out-Null
& $ots menu add | Out-Null
$menu = 'Registry::HKEY_CURRENT_USER\Software\Classes\*\shell\OpenToolShed'
Check 'sets up an assistant, the terminal and the right-click menu' ((Test-Path $skill) -and (Test-Path -LiteralPath $menu) -and (UserPath) -like "*$app*")

$open = Start-Assistant
Check 'installs over a running copy' ((Run $setup '/S') -eq 0 -and (Test-Path $skill) -and $open.WaitForExit(5000))
# This is how the installer replaces an older version.
Run "$app\uninstall.exe" "/S _?=$app" | Out-Null
Check 'an update keeps the assistant and the terminal' (-not (Test-Path $exe) -and (Test-Path $skill) -and (UserPath) -like "*$app*")
Run $setup '/S' | Out-Null

$open = Start-Assistant
Run "$app\uninstall.exe" '/S' | Out-Null
for ($i = 0; $i -lt 20 -and (Test-Path $app); $i++) { Start-Sleep 1 }
Check 'uninstalls completely, also while running' (-not (Test-Path $app))
Check 'takes itself out of all of them' (-not (Test-Path $skill) -and -not (Test-Path -LiteralPath $menu) -and (UserPath) -eq $pathBefore)
Check 'leaves the files of the user' (Test-Path "$work\clip.mp4")

Write-Host $(if ($failed) { "$failed checks failed" } else { 'All checks passed' })
exit $failed
