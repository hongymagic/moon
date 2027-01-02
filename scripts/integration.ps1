[CmdletBinding()]
param(
    [string]$BuildDirectory,
    [string]$ExtensionPath,
    [string]$MoonPath = (Join-Path $env:LOCALAPPDATA 'moon-dev\moon.exe'),
    [string]$TestwinPath = (Join-Path $env:LOCALAPPDATA 'moon-dev\testwin.exe'),
    [string]$ReportPath = (Join-Path $env:LOCALAPPDATA 'moon-dev\integration-results.json'),
    [string]$LiveUpdateVersion,
    [switch]$UpdateFromSettings,
    [string]$ProtectedCompanion,
    [switch]$GuardOnly,
    [switch]$StartupAssignmentOnly,
    [switch]$BindingEffectsOnly,
    [switch]$WorkspaceToolsOnly,
    [switch]$MixedDpiOnly,
    [switch]$AllowBackgroundDesktop
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'test-window-foreground.ps1')
if (@($GuardOnly,$StartupAssignmentOnly,$BindingEffectsOnly,$WorkspaceToolsOnly,$MixedDpiOnly,$LiveUpdateVersion | Where-Object { $_ }).Count -gt 1) { throw 'Choose only one focused integration mode.' }
if ($ProtectedCompanion) {
    . (Join-Path $PSScriptRoot 'ci/require-hosted-desktop.ps1')
    if (!$LiveUpdateVersion -or $ProtectedCompanion -ine (Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Moon\moon.exe')) {
        throw 'A protected handoff requires the installed UIAccess companion.'
    }
}
if ($UpdateFromSettings) {
    . (Join-Path $PSScriptRoot 'ci/require-hosted-desktop.ps1')
    if (!$LiveUpdateVersion -or !$env:WINDOWS_TARGET) { throw 'Missing hosted update fixture.' }
}
if ($MixedDpiOnly) {
    . (Join-Path $PSScriptRoot 'ci/require-hosted-desktop.ps1')
    if ($AllowBackgroundDesktop) { throw 'Mixed-DPI tests require a foreground desktop.' }
    . (Join-Path $PSScriptRoot 'test-mixed-dpi.ps1')
}
if (!$ExtensionPath) { $ExtensionPath = Join-Path $PSScriptRoot '..\examples\workspace-state.ps1' }
if ($BuildDirectory) {
    $MoonPath = Join-Path $BuildDirectory 'moon.exe'
    $TestwinPath = Join-Path $BuildDirectory 'testwin.exe'
    if (!$PSBoundParameters.ContainsKey('ReportPath')) { $ReportPath = Join-Path $PSScriptRoot '..\target\integration-results.json' }
}
$MoonPath = (Resolve-Path $MoonPath).Path
$TestwinPath = (Resolve-Path $TestwinPath).Path
$testDirectory = Join-Path ([IO.Path]::GetTempPath()) ('moon-integration-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($testDirectory)
$configFile = Join-Path $testDirectory 'config with spaces.toml'
$utf8 = New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText($configFile, "config-version = 1`n", $utf8)
if ($WorkspaceToolsOnly -or $MixedDpiOnly) {
    . (Join-Path $PSScriptRoot 'test-workspace-tools.ps1')
    . (Join-Path $PSScriptRoot 'test-workspace-drag.ps1')
    [IO.File]::WriteAllText($configFile, @'
config-version = 1
workspace-animation = false
single-window-max-width = 400
tile-drag = true
[bar]
enabled = false
[borders]
enabled = false
'@, $utf8)
}
if ($StartupAssignmentOnly) {
    [IO.File]::WriteAllText($configFile, @'
config-version = 1
[[rules]]
commands = ["move-to-workspace 10"]
matches = [{process={equals="testwin"},title={regex="^moon test window [12]$"}}]
[[rules]]
commands = ["move-to-workspace 1"]
matches = [{process={equals="testwin"},title={equals="moon test window 3"}}]
[[rules]]
commands = ["move-to-workspace 2"]
matches = [{process={equals="testwin"},title={equals="moon test window 4"}}]
'@, $utf8)
}
$buildEvidence = [pscustomobject]@{
    started_at = [DateTime]::UtcNow.ToString('o')
    os = [Environment]::OSVersion.VersionString
    moon = [pscustomobject]@{ path=$MoonPath; sha256=(Get-FileHash -LiteralPath $MoonPath -Algorithm SHA256).Hash }
    testwin = [pscustomobject]@{ path=$TestwinPath; sha256=(Get-FileHash -LiteralPath $TestwinPath -Algorithm SHA256).Hash }
    scope = if ($BindingEffectsOnly) { 'Owned four-window command effects via CLI/IPC; fixture config, hooks and surfaces disabled; not no-config or all-binding end-to-end acceptance.' } else { 'Existing lifecycle or focused integration scenario.' }
}
[IO.File]::WriteAllText((Join-Path $testDirectory 'build.json'), ($buildEvidence | ConvertTo-Json -Depth 4), $utf8)
$journalFile = Join-Path $env:LOCALAPPDATA ('moon\journal-v1-session' + [Diagnostics.Process]::GetCurrentProcess().SessionId + '.json')
$results = New-Object 'System.Collections.Generic.List[object]'
$helper = $null
$daemon = $null
$ownedDaemon = $null
$originals = @{}
$originalDpi = @{}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class MoonIntegrationNative {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    public delegate bool EnumProc(IntPtr hwnd, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr param);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint process);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll",SetLastError=true)] public static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll",SetLastError=true)] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int command);
    [DllImport("user32.dll",EntryPoint="GetWindowLongPtrW")] public static extern IntPtr GetWindowStyle(IntPtr hwnd, int index);
    [DllImport("user32.dll",EntryPoint="SetWindowLongPtrW")] public static extern IntPtr SetWindowStyle(IntPtr hwnd, int index, IntPtr value);
    [DllImport("user32.dll",SetLastError=true)] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint attribute, out Rect rect, uint size);
    [DllImport("dwmapi.dll", EntryPoint="DwmGetWindowAttribute")] static extern int DwmGetCloaked(IntPtr hwnd, uint attribute, out uint value, uint size);
    public static long[] Windows(uint process) { var handles = new List<long>(); EnumWindows((h,p) => { uint id; GetWindowThreadProcessId(h,out id); var name=new StringBuilder(256); GetClassName(h,name,256); if(id == process && IsWindowVisible(h) && name.ToString()=="MoonTestWindow") handles.Add(h.ToInt64()); return true; },IntPtr.Zero); return handles.ToArray(); }
    public static Rect Frame(long hwnd) { Rect value; int hr=DwmGetWindowAttribute(new IntPtr(hwnd),9,out value,16); Marshal.ThrowExceptionForHR(hr); return value; }
    public static uint Cloaked(long hwnd) { uint value; int hr=DwmGetCloaked(new IntPtr(hwnd),14,out value,4); Marshal.ThrowExceptionForHR(hr); return value; }
    public static uint Owner(long hwnd) { uint process; GetWindowThreadProcessId(new IntPtr(hwnd),out process); return process; }
    public static Rect Outer(long hwnd) { Rect value; if(!GetWindowRect(new IntPtr(hwnd),out value))throw new System.ComponentModel.Win32Exception();return value; }
}
'@
[void][MoonIntegrationNative]::SetThreadDpiAwarenessContext([IntPtr](-4))

function Invoke-Moon {
    [CmdletBinding(PositionalBinding=$false)]
    param([Parameter(ValueFromRemainingArguments=$true)][string[]]$Words, [int]$TimeoutSeconds=8)
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $MoonPath
    # ProcessStartInfo.ArgumentList is unavailable in Windows PowerShell 5.1.
    $quoted = foreach ($word in $Words) {
        if ($word -notmatch '["\s]' -and $word.Length -gt 0) { $word; continue }
        $escaped = [regex]::Replace($word, '(\\*)"', '$1$1\"')
        '"' + [regex]::Replace($escaped, '(\\+)$', '$1$1') + '"'
    }
    $start.Arguments = $quoted -join ' '
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $client = New-Object Diagnostics.Process
    $client.StartInfo = $start
    try {
        [void]$client.Start()
        $stdout = $client.StandardOutput.ReadToEndAsync()
        $stderr = $client.StandardError.ReadToEndAsync()
        if (!$client.WaitForExit($TimeoutSeconds*1000)) { $client.Kill(); throw 'moon client timed out' }
        if (!$stdout.Wait(2000) -or !$stderr.Wait(2000)) {
            if ($Words[0] -eq 'start') {
                try {
                    $running = Invoke-Moon query stats
                    if ([string]::Equals($running.executable, $MoonPath, [StringComparison]::OrdinalIgnoreCase)) { $script:ownedDaemon = [int]$running.process_id }
                } catch { }
            }
            throw 'An exited moon client left a redirected output stream open in a descendant process'
        }
        $text = $stdout.Result
        if ($client.ExitCode -ne 0) { throw "moon $($Words -join ' '): $($stderr.Result)" }
    } finally { $client.Dispose() }
    if ($text.Trim().StartsWith('{') -or $text.Trim().StartsWith('[')) { $parsed = $text | ConvertFrom-Json; foreach ($item in $parsed) { Write-Output $item }; return }
    return $text
}
function Wait-Until {
    param([scriptblock]$Condition, [string]$Description, [int]$Seconds=15)
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    $lastError = ''
    do {
        try { if (& $Condition) { return } } catch { $lastError = $_.Exception.Message }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out: $Description. $lastError"
}
function Record-Pass([string]$Name) {
    $results.Add([pscustomobject]@{ name=$Name; passed=$true; at=[DateTime]::UtcNow.ToString('o') })
    Write-Host "PASS $Name"
}
function Assert-Placements {
    Wait-Until -Description 'native frames match the committed placements' -Condition {
        $placements = @(Invoke-Moon query windows)
        if ($placements.Count -eq 0) { return $false }
        foreach ($placement in $placements) {
            $native = [MoonIntegrationNative]::Frame([long]$placement.id)
            $cloak = [MoonIntegrationNative]::Cloaked([long]$placement.id)
            if ($placement.visible) {
                if ($cloak -ne 0) { return $false }
                $actual = @($native.Left, $native.Top, ($native.Right-$native.Left), ($native.Bottom-$native.Top))
                $desired = @($placement.rect.x, $placement.rect.y, $placement.rect.width, $placement.rect.height)
                for ($index=0; $index -lt 4; $index++) { if ([Math]::Abs($actual[$index]-$desired[$index]) -gt 1) { return $false } }
            } elseif ($cloak -eq 0 -and $native.Left -gt -30000) { return $false }
        }
        return $true
    }
}
function State-Signature {
    $state = Invoke-Moon query world
    [pscustomobject]@{ active=$state.active; focused=$state.focused; workspaces=$state.workspaces; placements=@(Invoke-Moon query windows | Sort-Object id) } | ConvertTo-Json -Depth 64 -Compress
}
function Test-OriginalsRestored {
    foreach ($handle in [MoonIntegrationNative]::Windows([uint32]$helper.Id)) {
        if ([MoonIntegrationNative]::Cloaked($handle) -ne 0) { return $false }
        $frame = [MoonIntegrationNative]::Frame($handle)
        $original = $originals[[string]$handle]
        foreach ($edge in @('Left','Top','Right','Bottom')) { if ([Math]::Abs($frame.$edge-$original.$edge) -gt 1) { return $false } }
    }
    return !(Test-Path $journalFile)
}
function Read-RecoveryBytes {
    # A background writer atomically replaces the file. Keep delete-sharing on
    # this observer handle so reading a checkpoint cannot interrupt persistence.
    $stream = [IO.File]::Open($journalFile, [IO.FileMode]::Open, [IO.FileAccess]::Read, ([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete))
    $memory = New-Object IO.MemoryStream
    try { $stream.CopyTo($memory); return ,$memory.ToArray() }
    finally { $memory.Dispose(); $stream.Dispose() }
}
function Read-Recovery {
    $bytes = Read-RecoveryBytes
    return [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json
}
function Invoke-PublicRequest([hashtable]$Request) {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try { $pipeName = [MoonExtensionIdentity]::PipeName($identity.Token) } finally { $identity.Dispose() }
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $pipeName, [IO.Pipes.PipeDirection]::InOut, [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Identification)
    try {
        $pipe.Connect(5000)
        if ([MoonExtensionIdentity]::ServerImage($pipe.SafePipeHandle) -ine [IO.Path]::GetFullPath($MoonPath)) {throw 'The pipe does not belong to the owned Moon fixture.'}
        $reader = New-Object IO.StreamReader($pipe, $utf8, $false, 4096, $true)
        $writer = New-Object IO.StreamWriter($pipe, $utf8, 4096, $true)
        try {
            $writer.NewLine = "`n"
            $writer.AutoFlush = $true
            $writer.WriteLine(($Request | ConvertTo-Json -Depth 8 -Compress))
            $response = $reader.ReadLineAsync()
            if (!$response.Wait(5000)) { throw 'Public IPC request timed out' }
            if ($null -eq $response.Result) { throw 'Public IPC response ended before a complete frame' }
            return $response.Result | ConvertFrom-Json
        } finally { $reader.Dispose(); try { $writer.Dispose() } catch [IO.IOException] { } }
    } finally { $pipe.Dispose() }
}

function Assert-HelperIdentity([long]$Id) {
    $helper.Refresh()
    if ($helper.HasExited -or !$originals.ContainsKey([string]$Id) -or ![MoonIntegrationNative]::IsWindow([IntPtr]$Id) -or [MoonIntegrationNative]::Owner($Id) -ne $helper.Id) { throw 'An owned test window identity changed.' }
}
function Focus-EffectWindow([long]$Id) {
    Assert-HelperIdentity $Id
    $placement = @(Invoke-Moon query windows | Where-Object { [long]$_.id -eq $Id })
    if ($placement.Count -ne 1 -or !$placement[0].visible) { throw 'Refused to focus an inactive binding-effect window.' }
    if (!(Try-Set-MoonTestForeground $Id $helper.Id)) { throw 'Windows refused owned binding-effect foreground.' }
    Grant-MoonTestForeground $helper.Id $ownedDaemon
    Wait-Until -Seconds 5 -Description 'exact owned native and logical focus' -Condition {
        [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $Id -and [long](Invoke-Moon query world).focused -eq $Id
    }
}
function Test-EffectFrame($Actual,$Expected) {
    foreach ($edge in @('Left','Top','Right','Bottom')) { if ([Math]::Abs($Actual.$edge-$Expected.$edge) -gt 1) { return $false } }
    return $true
}
function Test-PersonalRuleToggle([long]$Window) {
    Assert-HelperIdentity $Window
    $original = [IO.File]::ReadAllText($configFile)
    $route = 'commands = ["move-to-workspace 1"]'
    $disabled = $original.Replace($route, "enabled = false`n$route")
    if ($disabled -eq $original) { throw 'Could not locate the middle assignment.' }
    $before = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $Window }
    $reason = $before.placement | ConvertTo-Json -Depth 5 -Compress
    if ($before.rules.Count -ne 1 -or !$before.placement.workspace_rule) { throw 'Expected an initial workspace rule.' }
    try {
        [IO.File]::WriteAllText($configFile, $disabled, $utf8)
        $null = Invoke-Moon reload
        Wait-Until -Description 'disabled personal rule leaves current matches' -Condition {
            $row = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $Window }
            $row.rules.Count -eq 0 -and ($row.placement | ConvertTo-Json -Depth 5 -Compress) -eq $reason
        }
        Assert-Placements
    } finally {
        [IO.File]::WriteAllText($configFile, $original, $utf8)
        $null = Invoke-Moon reload
    }
    Wait-Until -Description 'personal rule returns to its original position' -Condition {
        $row = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $Window }
        $row.rules.Count -eq 1 -and $row.rules[0].index -eq $before.rules[0].index -and
            ($row.placement | ConvertTo-Json -Depth 5 -Compress) -eq $reason
    }
    Assert-Placements
    Record-Pass 'disabling and re-enabling a personal rule preserves admission history and native frames'
}

function Test-AssignedReopen([hashtable]$HandlesByTitle, [hashtable]$Assignments) {
    $app = $HandlesByTitle['moon test window 1']
    $source = $HandlesByTitle['moon test window 3']
    $members = @{}
    foreach ($title in $Assignments.Keys) { $members[[string]$HandlesByTitle[$title]] = $Assignments[$title] }
    foreach ($activate in @($false, $true)) {
        $null = Invoke-Moon workspace 10
        Assert-Placements
        Assert-HelperIdentity $app
        if (![MoonTestForeground]::Request($app, $helper.Id, 0x8064, 0)) { throw 'Could not hide the assigned helper.' }
        Wait-Until -Description 'assigned window closes to the tray' -Condition {
            (Invoke-Moon query world).windows."$app".suspended -and ![MoonIntegrationNative]::IsWindowVisible([IntPtr]$app)
        }
        $null = Invoke-Moon workspace 1
        Assert-Placements
        Assert-HelperIdentity $source
        $skipForeground = $activate -and !(Try-Set-MoonTestForeground $source $helper.Id)
        if ($skipForeground) {
            if (!$AllowBackgroundDesktop) { throw 'Windows refused to activate the helper on workspace 1.' }
            $results.Add([pscustomobject]@{ name='foreground assigned reopen'; skipped=$true; reason='Windows refused foreground for the source window.' })
            Write-Host 'SKIP foreground assigned reopen'
        }
        Assert-HelperIdentity $app
        $show = if ($activate -and !$skipForeground) { 5 } else { 4 } # SW_SHOW or SW_SHOWNOACTIVATE
        if (![MoonIntegrationNative]::ShowWindowAsync([IntPtr]$app, $show)) { throw 'Could not reopen the assigned helper.' }
        if ($activate -and !$skipForeground) {
            Assert-EffectWorkspace '10' $members $app
            Record-Pass 'foreground reopen selects workspace 10 and reveals both assigned tiles'
        } else {
            Wait-Until -Description 'background reopen stays hidden on workspace 10' -Condition {
                $world = Invoke-Moon query world
                $active = $world.active.PSObject.Properties[[string]$world.active_monitor].Value
                $window = $world.windows."$app"
                !$window.suspended -and $world.workspaces[$window.workspace].name -eq '10' -and
                    $world.workspaces[$active].name -eq '1' -and [long]$world.focused -eq $source
            }
            Assert-Placements
            if (!$skipForeground) { Record-Pass 'background reopen preserves workspace 1 and its tile' }
        }
    }
}
function Test-ShutdownVisibility([hashtable]$HandlesByTitle) {
    $hidden = $HandlesByTitle['moon test window 1']
    $minimized = $HandlesByTitle['moon test window 2']
    $null = Invoke-Moon workspace 10
    Assert-Placements
    $visible = @((Invoke-Moon query windows) | Where-Object visible | ForEach-Object { [long]$_.id })
    if ($visible.Count -ne 2 -or $hidden -notin $visible -or $minimized -notin $visible) {
        throw 'Expected the two shutdown fixture windows to occupy workspace 10.'
    }
    foreach ($handle in @($hidden, $minimized)) {
        Assert-HelperIdentity $handle
        if (![MoonIntegrationNative]::IsWindowVisible([IntPtr]$handle) -or [MoonIntegrationNative]::IsIconic([IntPtr]$handle)) {
            throw "Window $handle was already hidden or minimized before the fixture acted."
        }
    }
    # The owner handles WM_APP + 100 on its own GUI thread. Only this test opts it in.
    if (![MoonTestForeground]::Request($hidden, $helper.Id, 0x8064, 0) -or
        ![MoonTestForeground]::Request($minimized, $helper.Id, 0x8064, 7)) {
        throw 'The fixture could not hide and minimize its own windows.'
    }
    Wait-Until -Description 'both living windows suspend after their owner changes their show state' -Condition {
        $state = Invoke-Moon query world
        $state.windows."$hidden".suspended -and $state.windows."$minimized".suspended -and
            ![MoonIntegrationNative]::IsWindowVisible([IntPtr]$hidden) -and [MoonIntegrationNative]::IsIconic([IntPtr]$minimized)
    }
    $null = Invoke-Moon exit
    if (!$daemon.WaitForExit(10000) -or $daemon.ExitCode -ne 0) { throw 'Moon did not exit gracefully within ten seconds.' }
    Wait-Until -Description 'graceful shutdown retires its watchdog and recovery journal' -Condition {
        !(Test-Path $journalFile) -and @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0
    }
    $observations = foreach ($title in ($HandlesByTitle.Keys | Sort-Object)) {
        $handle = $HandlesByTitle[$title]
        Assert-HelperIdentity $handle
        $visible = [MoonIntegrationNative]::IsWindowVisible([IntPtr]$handle)
        $iconic = [MoonIntegrationNative]::IsIconic([IntPtr]$handle)
        $cloak = [MoonIntegrationNative]::Cloaked($handle)
        $passed = if ($handle -eq $hidden) {
            !$visible -and !$iconic
        } elseif ($handle -eq $minimized) {
            $visible -and $iconic
        } else {
            $visible -and !$iconic -and $cloak -eq 0 -and
                (Test-EffectFrame ([MoonIntegrationNative]::Frame($handle)) $originals[[string]$handle])
        }
        [pscustomobject]@{ title=$title; id=$handle; visible=$visible; minimized=$iconic; cloak=$cloak; passed=$passed }
    }
    [IO.File]::WriteAllText((Join-Path $testDirectory 'shutdown-visibility.json'), ($observations | ConvertTo-Json), $utf8)
    if (@($observations | Where-Object { !$_.passed }).Count) {
        throw "Graceful shutdown changed application visibility or failed to restore an original frame: $($observations | ConvertTo-Json -Compress)"
    }
    Record-Pass 'graceful exit preserves the app-hidden and minimized siblings and restores both inactive windows'
}
function Assert-EffectWorkspace([string]$Name,[hashtable]$Members,[long]$ExpectedFocus=0) {
    Wait-Until -Seconds 5 -Description "workspace $Name exact memberships, visibility and focus" -Condition {
        $world = Invoke-Moon query world
        $active = $world.active.PSObject.Properties[[string]$world.active_monitor].Value
        if ($world.workspaces[$active].name -ne $Name -or @($world.windows.PSObject.Properties).Count -ne 4) { return $false }
        $placements = @(Invoke-Moon query windows)
        if ($placements.Count -ne 4) { return $false }
        foreach ($entry in $world.windows.PSObject.Properties) {
            if (!$Members.ContainsKey($entry.Name) -or $world.workspaces[$entry.Value.workspace].name -ne $Members[$entry.Name]) { return $false }
            Assert-HelperIdentity ([long]$entry.Name)
            $placement = @($placements | Where-Object { [string]$_.id -eq $entry.Name })
            if ($placement.Count -ne 1 -or $placement[0].visible -ne ($Members[$entry.Name] -eq $Name)) { return $false }
        }
        if ($ExpectedFocus -and [long]$world.focused -ne $ExpectedFocus) { return $false }
        return !$world.focused -or [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq [long]$world.focused
    }
    Assert-Placements
}
function Save-EffectStep([string]$Name) {
    $world = Invoke-Moon query world
    $native = foreach ($key in $originals.Keys) {
        Assert-HelperIdentity ([long]$key)
        [pscustomobject]@{id=[long]$key;frame=[MoonIntegrationNative]::Frame([long]$key);cloak=[MoonIntegrationNative]::Cloaked([long]$key)}
    }
    $effectSteps.Add([pscustomobject]@{name=$Name;active=$world.active;focused=$world.focused;paused=$world.paused;workspaces=$world.workspaces;native=@($native)})
    [IO.File]::WriteAllText((Join-Path $testDirectory 'binding-effects.json'), ($effectSteps.ToArray() | ConvertTo-Json -Depth 64), $utf8)
}
function Invoke-BindingEffects {
    $effectSteps = New-Object 'System.Collections.Generic.List[object]'
    $world = Invoke-Moon query world
    if (@($world.monitors).Count -ne 1 -or @($world.workspaces).Count -ne 10) { throw 'The focused binding-effects fixture requires one monitor and the ten default workspaces; monitor scenarios are separate.' }
    for ($index=0; $index -lt 10; $index++) { if ($world.workspaces[$index].name -ne [string]($index+1)) { throw 'The numbered workspace defaults changed.' } }
    $ids = @($originals.Keys | ForEach-Object { [long]$_ } | Sort-Object)
    if ($ids.Count -ne 4) { throw 'Expected exactly four retained binding-effect HWNDs.' }
    $anchor=$ids[0];$inserted=$ids[1];$third=$ids[2]
    $members=@{};foreach ($id in $ids) { $members[[string]$id]='1' }
    $null=Invoke-Moon workspace 1
    Focus-EffectWindow $anchor
    Assert-EffectWorkspace '1' $members
    # Reuse owned windows as new insertions; never create or manipulate a user app.
    foreach ($id in $ids[1..3]) {
        Focus-EffectWindow $id;$null=Invoke-Moon move-to-workspace 10
        $members[[string]$id]='10';Assert-EffectWorkspace '1' $members
    }
    foreach ($axis in @('vertical','horizontal')) {
        Focus-EffectWindow $anchor
        $opposite=if ($axis -eq 'vertical') { 'horizontal' } else { 'vertical' }
        $null=Invoke-Moon -Words @('direction',$opposite)
        $before=[MoonIntegrationNative]::Frame($anchor)
        $null=Invoke-Moon toggle-direction
        if ((Invoke-Moon query world).workspaces[0].tree.axis -ne $axis) { throw 'Toggle direction did not change the single-window insertion axis.' }
        Assert-Placements
        if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $before)) { throw 'Changing an insertion hint unexpectedly resized a single window.' }
        $null=Invoke-Moon workspace 10;Assert-EffectWorkspace '10' $members
        Focus-EffectWindow $inserted;$null=Invoke-Moon move-to-workspace 1 --follow
        $members[[string]$inserted]='1';Assert-EffectWorkspace '1' $members $inserted
        $first=[MoonIntegrationNative]::Frame($anchor);$second=[MoonIntegrationNative]::Frame($inserted)
        if ($axis -eq 'vertical') {
            $arranged=$first.Bottom -lt $second.Top -and $first.Left -eq $second.Left -and $first.Right -eq $second.Right
            $forward='down';$back='up'
        } else {
            $arranged=$first.Right -lt $second.Left -and $first.Top -eq $second.Top -and $first.Bottom -eq $second.Bottom
            $forward='right';$back='left'
        }
        if (!$arranged -or (Test-EffectFrame $first $before)) { throw "New insertion did not produce the independently expected $axis split." }
        Save-EffectStep "$axis split after toggle and owned insertion"
        Focus-EffectWindow $anchor
        foreach ($direction in @($forward,$back)) {
            $target=if ($direction -eq $forward) { $inserted } else { $anchor }
            $null=Invoke-Moon -Words @('focus',$direction)
            Assert-EffectWorkspace '1' $members $target
            Save-EffectStep "focus $direction activates the exact neighbor"
        }
        $null=Invoke-Moon -Words @('move',$forward)
        Assert-EffectWorkspace '1' $members $anchor
        if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $second) -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($inserted)) $first)) { throw "Move $forward did not exchange the two native slots." }
        Save-EffectStep "move $forward exchanges native slots"
        $null=Invoke-Moon -Words @('move',$back)
        Assert-EffectWorkspace '1' $members $anchor
        if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $first) -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($inserted)) $second)) { throw "Move $back did not restore both native slots." }
        Save-EffectStep "move $back restores native slots"
        Record-Pass "$axis insertion, exact neighbor focus, and both directional reorders"
        if ($axis -eq 'vertical') {
            Focus-EffectWindow $inserted;$null=Invoke-Moon move-to-workspace 10
            $members[[string]$inserted]='10';Assert-EffectWorkspace '1' $members
        }
    }
    # With siblings, toggle-direction is deferred until insertion, not a reflow.
    Focus-EffectWindow $anchor
    $left=[MoonIntegrationNative]::Frame($anchor);$right=[MoonIntegrationNative]::Frame($inserted)
    $null=Invoke-Moon toggle-direction;Assert-Placements
    if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $left) -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($inserted)) $right)) { throw 'A deferred split hint moved existing siblings before insertion.' }
    $null=Invoke-Moon workspace 10;Assert-EffectWorkspace '10' $members
    Focus-EffectWindow $third;$null=Invoke-Moon move-to-workspace 1 --follow
    $members[[string]$third]='1';Assert-EffectWorkspace '1' $members $third
    $top=[MoonIntegrationNative]::Frame($anchor);$bottom=[MoonIntegrationNative]::Frame($third)
    if ($top.Bottom -ge $bottom.Top -or $top.Left -ne $left.Left -or $top.Right -ne $left.Right -or $bottom.Left -ne $left.Left -or $bottom.Right -ne $left.Right -or $top.Top -ne $left.Top -or $bottom.Bottom -ne $left.Bottom -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($inserted)) $right)) { throw 'Deferred insertion did not split only the anchored native slot vertically.' }
    Save-EffectStep 'deferred split changes only the anchored slot on insertion'
    Record-Pass 'toggle direction preserves existing siblings and affects the next owned insertion'

    Focus-EffectWindow $anchor
    $tiled=[MoonIntegrationNative]::Frame($anchor);$state=Invoke-Moon query world
    $bounds=$state.monitors[0].bounds
    $full=[pscustomobject]@{Left=$bounds.x;Top=$bounds.y;Right=($bounds.x+$bounds.width);Bottom=($bounds.y+$bounds.height)}
    $null=Invoke-Moon toggle-fullscreen
    Wait-Until -Seconds 5 -Description 'manual fullscreen flag and full physical monitor bounds' -Condition {
        $w=Invoke-Moon query world
        $w.windows.PSObject.Properties[[string]$anchor].Value.fullscreen -and (Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $full)
    }
    if (Test-EffectFrame $tiled $full) { throw 'Fullscreen fixture did not start with a smaller tiled frame.' }
    Assert-Placements;Save-EffectStep 'manual fullscreen fills physical monitor bounds'
    $null=Invoke-Moon toggle-fullscreen
    Wait-Until -Seconds 5 -Description 'manual fullscreen clears and restores the original tile' -Condition {
        $w=Invoke-Moon query world
        !$w.windows.PSObject.Properties[[string]$anchor].Value.fullscreen -and (Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $tiled)
    }
    Assert-Placements;Record-Pass 'manual fullscreen changes native bounds and restores the exact tile'

    $treeBefore=(Invoke-Moon query world).workspaces | ConvertTo-Json -Depth 64 -Compress
    $null=Invoke-Moon pause
    if (!(Invoke-Moon query world).paused -or @(Invoke-Moon query windows).Count -ne 0) { throw 'Pause did not disable placement effects.' }
    Assert-HelperIdentity $anchor
    $outer=[MoonIntegrationNative]::Outer($anchor)
    $offset=[pscustomobject]@{Left=($tiled.Left+17);Top=($tiled.Top+11);Right=($tiled.Right+17);Bottom=($tiled.Bottom+11)}
    if (![MoonIntegrationNative]::SetWindowPos([IntPtr]$anchor,[IntPtr]::Zero,($outer.Left+17),($outer.Top+11),0,0,0x15)) { throw 'Could not move the owned paused fixture.' }
    Wait-Until -Seconds 5 -Description 'owned paused window accepts manual placement' -Condition { Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $offset }
    Start-Sleep -Milliseconds 1250
    if (!(Invoke-Moon query world).paused -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $offset) -or (((Invoke-Moon query world).workspaces | ConvertTo-Json -Depth 64 -Compress) -ne $treeBefore)) { throw 'Paused maintenance changed the owned native frame or workspace trees.' }
    Save-EffectStep 'pause preserves a manual owned-window move across maintenance'
    $null=Invoke-Moon pause;Assert-EffectWorkspace '1' $members $anchor
    if ((Invoke-Moon query world).paused -or !(Test-EffectFrame ([MoonIntegrationNative]::Frame($anchor)) $tiled) -or (((Invoke-Moon query world).workspaces | ConvertTo-Json -Depth 64 -Compress) -ne $treeBefore)) { throw 'Resume did not restore the exact tiled frame and persistent trees.' }
    Save-EffectStep 'resume reapplies the saved native tile'
    Record-Pass 'pause leaves manual placement alone and resume restores tiling'

    foreach ($number in @(2,3,4,5,6,7,8,9,10,1)) {
        $name=[string]$number
        $null=Invoke-Moon -Words @('move-to-workspace',$name,'--follow')
        $members[[string]$anchor]=$name
        Assert-EffectWorkspace $name $members $anchor
        Save-EffectStep "move-and-follow $name exact membership, focus and visibility"
    }
    Record-Pass 'move-and-follow visits every numbered destination with exact native visibility'
    $null=Invoke-Moon workspace 10;Assert-EffectWorkspace '10' $members
    foreach ($number in 1..10) {
        $name=[string]$number;$null=Invoke-Moon -Words @('workspace',$name)
        Assert-EffectWorkspace $name $members
        Save-EffectStep "workspace $name exact active workspace and unchanged memberships"
    }
    Record-Pass 'all ten workspace selections preserve membership and show only their owned windows'
    $null=Invoke-Moon exit
    Wait-Until -Description 'all four original binding-effect windows survive and regain their frames' -Condition {
        $helper.Refresh();if ($helper.HasExited) { return $false }
        $survivors=@([MoonIntegrationNative]::Windows([uint32]$helper.Id))
        if ($survivors.Count -ne 4 -or @($survivors | Where-Object { !$originals.ContainsKey([string]$_) }).Count) { return $false }
        return Test-OriginalsRestored
    }
    Record-Pass 'binding-effect fixture restores original frames on exit'
}

try {
    # Existing daemons and helper windows belong to the user or another test run.
    $existing = @(Get-Process -Name @('moon','testwin') -ErrorAction SilentlyContinue)
    if ($existing.Count -gt 0) { throw 'Close existing moon/testwin test instances before running integration tests.' }
    if ($BindingEffectsOnly -and @(Get-Process -Name @('glazewm','komorebi','whim','zebar','tacky','tacky-borders') -ErrorAction SilentlyContinue).Count) { throw 'The binding-effects fixture requires Moon to be the sole manager and bar/border owner.' }
    if (Test-Path $journalFile) { throw 'A previous recovery journal exists; restore it before running the isolated integration suite.' }
    if (Get-Process -Name glazewm -ErrorAction SilentlyContinue) {
        $glazeConfig = Join-Path $env:USERPROFILE '.glzr\glazewm\config.yaml'
        if (!(Test-Path $glazeConfig) -or !(Select-String -Path $glazeConfig -Pattern 'testwin' -Quiet)) { throw 'GlazeWM must ignore testwin before running the isolated integration suite.' }
    }
    $helperStart = New-Object Diagnostics.ProcessStartInfo
    $helperStart.FileName = $TestwinPath
    $helperStart.Arguments = '4'
    $helperStart.UseShellExecute = $false
    $helperStart.CreateNoWindow = $true
    if ($StartupAssignmentOnly) { $helperStart.EnvironmentVariables['MOON_TESTWIN_SHUTDOWN_VISIBILITY'] = '1' }
    if ($WorkspaceToolsOnly) { $helperStart.EnvironmentVariables['MOON_TESTWIN_TILE_MINIMUM'] = '1' }
    $helper = [Diagnostics.Process]::Start($helperStart)
    Wait-Until -Description 'four helper windows open' -Condition { @([MoonIntegrationNative]::Windows([uint32]$helper.Id)).Count -eq 4 }
    foreach ($handle in [MoonIntegrationNative]::Windows([uint32]$helper.Id)) {
        $originals[[string]$handle] = [MoonIntegrationNative]::Frame($handle)
        if ($MixedDpiOnly) { $originalDpi[$handle] = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$handle) }
    }
    $startOptions = @('start','--background','--only','testwin','--no-hook','--config',$configFile)
    if ($WorkspaceToolsOnly -or $MixedDpiOnly) { $startOptions += '--surfaces' }
    if ($ProtectedCompanion) {
        # UIAccess starts through the shell broker. A separate ordinary Moon
        # CLI queries the verified Program Files server through the public pipe.
        $launch = [Diagnostics.ProcessStartInfo]::new($ProtectedCompanion)
        $launch.UseShellExecute = $true
        $launch.WindowStyle = 'Hidden'
        $launch.Arguments = 'start --only testwin --no-hook --config "' + $configFile + '"'
        $daemon = [Diagnostics.Process]::Start($launch)
        $ownedDaemon = $daemon.Id
        Wait-Until -Seconds 20 -Description 'brokered UIAccess owner is ready' -Condition {
            $stats = Invoke-Moon query stats
            $stats.process_id -eq $ownedDaemon -and $stats.token.ui_access
        }
        Record-Pass 'brokered UIAccess daemon owns the desktop fixture'
    } else {
        $background = Invoke-Moon -TimeoutSeconds 20 @startOptions
        $ownedDaemon = [int]$background.process_id
        $daemon = [Diagnostics.Process]::GetProcessById($ownedDaemon)
        if (!$background.ready -or $daemon.HasExited) { throw 'Background launcher returned before its daemon was ready' }
        [IO.File]::WriteAllText((Join-Path $testDirectory 'background-start.json'), ($background | ConvertTo-Json), $utf8)
        Record-Pass 'background launcher exits with a ready independent daemon'
    }
    Wait-Until -Description 'daemon adopts four test windows' -Condition { (Invoke-Moon query stats).managed_windows -eq 4 }
    if ($LiveUpdateVersion) {
        $null = Invoke-Moon -Words @('move-to-workspace','2','--follow')
        $null = Invoke-Moon workspace 1
        Assert-Placements
        if (@(Invoke-Moon query windows | Where-Object visible).Count -ne 3) { throw 'Expected one hidden window on workspace 2.' }
        $before = State-Signature
        [IO.File]::WriteAllText((Join-Path $testDirectory 'before-update.json'), $before, $utf8)
        $oldOwner = (Read-Recovery).owner
        if ($oldOwner -ne $ownedDaemon -or (Invoke-Moon query stats).version -eq $LiveUpdateVersion) {
            throw 'Unexpected original daemon identity.'
        }
        if ($UpdateFromSettings) {
            $source = 'Settings'
            $env:MOON_TEST_UPDATE_SCOPE = if ($ProtectedCompanion) { 'Machine' } else { 'User' }
            try {
                cargo test --locked --target $env:WINDOWS_TARGET -p moon-win --lib -- --ignored --exact --nocapture installation::updates::fixture::settings_installs_signed_fixture
                if ($LASTEXITCODE) { throw 'The non-administrator Settings update request failed.' }
            } finally { $env:MOON_TEST_UPDATE_SCOPE = $null }
        } else {
            $source = 'scheduled'
            $task = if ($ProtectedCompanion) { 'MoonWM.Update.Machine' } else { 'MoonWM.Update.' + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }
            Start-ScheduledTask -TaskName $task
        }
        Wait-Until -Seconds 120 -Description 'newly installed release adopts all four windows' -Condition {
            $record = Read-Recovery
            if ($record.owner -eq $oldOwner) { return $false }
            $script:ownedDaemon = $record.owner
            $stats = Invoke-Moon query stats
            $stats.token.ui_access -eq [bool]$ProtectedCompanion -and $stats.version -ceq $LiveUpdateVersion -and $stats.managed_windows -eq 4 -and $stats.config_path -eq $configFile
        }
        $after = State-Signature
        [IO.File]::WriteAllText((Join-Path $testDirectory 'after-update.json'), $after, $utf8)
        if ($before -cne $after) { throw 'Update changed workspace trees, focus or placements.' }
        Assert-Placements
        Record-Pass "$source update to $LiveUpdateVersion preserves workspace trees, focus, hidden windows and native frames"
        $null = Invoke-Moon exit
        Wait-Until -Description 'all four original windows regain their frames after updating' -Condition {
            @([MoonIntegrationNative]::Windows([uint32]$helper.Id)).Count -eq 4 -and
                (Test-OriginalsRestored) -and !(Get-Process -Name moon -ErrorAction SilentlyContinue)
        }
        Record-Pass 'updated daemon restores the original windows on exit'
        return
    }
    if ($BindingEffectsOnly) { Invoke-BindingEffects;return }
    if ($StartupAssignmentOnly) {
        $state = Invoke-Moon query world
        $stats = Invoke-Moon query stats
        if (![string]::Equals([IO.Path]::GetFullPath($stats.config_path), [IO.Path]::GetFullPath($configFile), [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Startup loaded a different configuration file'
        }
        if ($stats.last_error) { throw "Startup reported an error: $($stats.last_error)" }
        $expected = @{'moon test window 1'='10';'moon test window 2'='10';'moon test window 3'='1';'moon test window 4'='2'}
        $seen = @{}
        foreach ($entry in $state.windows.PSObject.Properties) {
            $window = $entry.Value
            $name = [string]$window.info.title
            if (!$expected.ContainsKey($name) -or $seen.ContainsKey($name) -or $window.info.process_id -ne $helper.Id) {
                throw 'Startup adopted an unexpected or duplicate window identity'
            }
            $seen[$name] = [long]$window.info.id
            if ($state.workspaces[$window.workspace].name -ne $expected[$name] -or $window.floating -or $window.suspended) {
                throw "Pre-existing helper $name was not tiled in its configured workspace"
            }
        }
        if ($seen.Count -ne 4) { throw 'Startup did not adopt every pre-existing helper' }
        [IO.File]::WriteAllText((Join-Path $testDirectory 'startup-assignments.json'), ($state | ConvertTo-Json -Depth 64), $utf8)
        Record-Pass 'pre-existing windows receive their individual workspace rules at startup'
        foreach ($name in @('1','2','10')) {
            $null = Invoke-Moon -Words @('workspace', $name)
            Assert-Placements
            $visible = @((Invoke-Moon query windows) | Where-Object visible | ForEach-Object {[long]$_.id})
            foreach ($title in $expected.Keys) {
                if ($expected[$title] -eq $name -and $seen[$title] -notin $visible) {
                    throw "Assigned helper $title did not appear on workspace $name"
                }
            }
        }
        Record-Pass 'assigned workspaces reveal exact native tiles and hide inactive tiles'
        Test-PersonalRuleToggle $seen['moon test window 3']
        Test-AssignedReopen $seen $expected
        $null = Invoke-Moon exit
        Wait-Until -Description 'startup assignment fixture restores all original windows' -Condition { Test-OriginalsRestored }
        Record-Pass 'startup assignment fixture restores original frames on exit'
        Wait-Until -Description 'first startup assignment daemon and watchdog have exited' -Condition {
            @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0
        }
        $ownedDaemon = $null
        $daemon.Dispose()
        $background = Invoke-Moon -TimeoutSeconds 20 start --background --only testwin --no-hook --config $configFile
        $ownedDaemon = [int]$background.process_id
        $daemon = [Diagnostics.Process]::GetProcessById($ownedDaemon)
        $null = $daemon.Handle
        if (!$background.ready -or $daemon.HasExited) { throw 'The shutdown visibility fixture daemon did not start.' }
        Wait-Until -Description 'shutdown fixture daemon manages the same four windows' -Condition {
            (Invoke-Moon query stats).managed_windows -eq 4
        }
        Test-ShutdownVisibility $seen
        $ownedDaemon = $null
        return
    }
    Assert-Placements
    Record-Pass 'four native windows tile exactly'
    $extension = (& $ExtensionPath -Once -DaemonPath $MoonPath) | ConvertFrom-Json
    if (@($extension.workspaces).Count -ne 10) { throw 'The standalone IPC extension could not query all workspaces' }
    $guardState = Invoke-Moon query world
    $guardWindows = @($guardState.windows.PSObject.Properties.Name | Sort-Object)
    $wrongFocus = [long](@($guardWindows | Where-Object { [long]$_ -ne [long]$guardState.focused })[0])
    $guardResponse = Invoke-PublicRequest @{ version=1; id='guard-regression'; method='command'; commands=@('close'); expected_focus=$wrongFocus }
    [IO.File]::WriteAllText((Join-Path $testDirectory 'guard-rejection.json'), ($guardResponse | ConvertTo-Json -Depth 8), $utf8)
    if ($guardResponse.ok -or $guardResponse.error -ne 'focus changed; guarded commands were not executed') { throw 'Mismatched focus guard did not explicitly reject close' }
    Start-Sleep -Milliseconds 100
    $afterGuard = @((Invoke-Moon query world).windows.PSObject.Properties.Name | Sort-Object)
    if (($afterGuard -join ',') -ne ($guardWindows -join ',')) { throw 'Rejected close changed the managed window set' }
    foreach ($id in $guardWindows) { if (![MoonIntegrationNative]::IsWindow([IntPtr][long]$id)) { throw 'Rejected close destroyed a native helper HWND' } }
    if (@([MoonIntegrationNative]::Windows([uint32]$helper.Id)).Count -ne 4) { throw 'Rejected close changed the native helper window set' }
    Record-Pass 'standalone public IPC extension and guarded close rejection'
    if ($GuardOnly) { return }
    if ($WorkspaceToolsOnly -or $MixedDpiOnly) {
        # Both fixtures send guarded drop requests using the extension identity loaded above.
        if ($MixedDpiOnly) { Test-MixedDpi } else { Test-WorkspaceTools }
        $null = Invoke-Moon exit
        Wait-Until -Description 'workspace tools release every original helper frame' -Condition {
            if (!$daemon.HasExited -or @([MoonIntegrationNative]::Windows([uint32]$helper.Id)).Count -ne 4 -or
                !(Test-OriginalsRestored)) { return $false }
            foreach ($id in $originalDpi.Keys) {
                if ([MoonIntegrationNative]::GetDpiForWindow([IntPtr]$id) -ne $originalDpi[$id]) { return $false }
            }
            return $true
        }
        $ownedDaemon = $null
        if ($MixedDpiOnly) {
            Record-Pass 'exit restores all four original frames, DPI and visibility and clears the journal'
        } else {
            Record-Pass 'workspace tools restore the pinned, stashed and tiled helpers on exit'
            if (!$ProtectedCompanion) { Test-RememberedPlacement }
        }
        return
    }
    $beforeMinimize = (Invoke-Moon query world).workspaces[0].tree | ConvertTo-Json -Depth 64 -Compress
    $minimizeId = (Invoke-Moon query world).focused
    [void][MoonIntegrationNative]::ShowWindowAsync([IntPtr][long]$minimizeId, 6)
    Wait-Until -Description 'minimized window suspends without being moved' -Condition { @(Invoke-Moon query windows).Count -eq 3 }
    Assert-Placements
    if (((Invoke-Moon query world).workspaces[0].tree | ConvertTo-Json -Depth 64 -Compress) -ne $beforeMinimize) { throw 'Minimizing changed persistent tree membership' }
    [void][MoonIntegrationNative]::ShowWindowAsync([IntPtr][long]$minimizeId, 9)
    Wait-Until -Description 'restored window returns to tiling' -Condition { @(Invoke-Moon query windows).Count -eq 4 }
    Assert-Placements
    Record-Pass 'minimize restores the same tree slot'

    $beforeTray=@(Invoke-Moon query windows | Sort-Object id)
    $beforeTrayLayout=$beforeTray | ConvertTo-Json -Depth 8 -Compress
    $trayId=[long](Invoke-Moon query world).focused
    if ([MoonIntegrationNative]::Owner($trayId) -ne $helper.Id) { throw 'Expected an owned helper for the tray-close check.' }
    # Chromium hides its top-level HWND with SWP_HIDEWINDOW, retaining the process and window.
    $keepFrame=0x0001 -bor 0x0002 -bor 0x0004 -bor 0x0010 # NOSIZE, NOMOVE, NOZORDER, NOACTIVATE
    if (![MoonIntegrationNative]::SetWindowPos([IntPtr]$trayId,[IntPtr]::Zero,0,0,0,0,($keepFrame -bor 0x0080))) { throw 'Could not hide the tray-close helper.' }
    Wait-Until -Description 'tray-hidden window releases its tile while its handle is alive' -Condition {
        $placements=@(Invoke-Moon query windows)
        [MoonIntegrationNative]::Owner($trayId) -eq $helper.Id -and ![MoonIntegrationNative]::IsWindowVisible([IntPtr]$trayId) -and
            (Invoke-Moon query world).windows."$trayId".suspended -and $placements.Count -eq ($beforeTray.Count-1) -and $trayId -notin $placements.id
    }
    Assert-Placements
    if ([MoonIntegrationNative]::Owner($trayId) -ne $helper.Id) { throw 'The tray-close helper lost its original window.' }
    if (![MoonIntegrationNative]::SetWindowPos([IntPtr]$trayId,[IntPtr]::Zero,0,0,0,0,($keepFrame -bor 0x0040))) { throw 'Could not show the tray-close helper.' }
    Wait-Until -Description 'reopening the same window restores the original tiles' -Condition {
        [MoonIntegrationNative]::IsWindowVisible([IntPtr]$trayId) -and
            ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -eq $beforeTrayLayout)
    }
    Assert-Placements
    Record-Pass 'close to tray releases the tile and reopening restores the same window and layout'

    $orderedTiles=@(Invoke-Moon query windows | Where-Object visible | Sort-Object {$_.rect.x})
    $focusSource=$orderedTiles[-1].id
    $foregroundAvailable=Try-Set-MoonTestForeground $focusSource $helper.Id
    if ($foregroundAvailable) {
        Wait-Until -Description 'Moon observes the owned foreground window' -Condition { [long](Invoke-Moon query world).focused -eq [long]$focusSource }
        Grant-MoonTestForeground $helper.Id $ownedDaemon
    } else {
        if (!$AllowBackgroundDesktop) {throw 'Windows refused to activate the owned test window.'}
        $focusSource=[long](Invoke-Moon query world).focused
        $reason='This runner did not grant foreground activation to its own test window.'
        $results.Add([pscustomobject]@{name='native foreground and borderless fullscreen';skipped=$true;reason=$reason})
        Write-Host "SKIP native foreground and borderless fullscreen. $reason"
    }
    $focusDirection=if($focusSource -eq $orderedTiles[0].id){'right'}else{'left'}

    foreach ($command in @(@('focus',$focusDirection),@('move','right'),@('resize','width','+2%'),@('toggle-direction'))) {
        $null = Invoke-Moon @command
        Assert-Placements
        if ($command[0] -eq 'focus') {
            Wait-Until -Description 'focus command selects an owned helper' -Seconds 5 -Condition {
                $focused=[long](Invoke-Moon query world).focused
                $focused -ne $focusSource -and $originals.ContainsKey([string]$focused) -and
                    (!$foregroundAvailable -or [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $focused)
            }
        }
    }
    Record-Pass 'focus move resize and direction commands'
    $null = Invoke-Moon toggle-floating
    if (!(@(Invoke-Moon query windows | Where-Object floating).Count -eq 1)) { throw 'Floating toggle did not change exactly one window' }
    Assert-Placements
    $null = Invoke-Moon toggle-floating
    $null = Invoke-Moon toggle-fullscreen
    Assert-Placements
    $null = Invoke-Moon toggle-fullscreen
    Assert-Placements
    Record-Pass 'floating and fullscreen transitions'

    if ($foregroundAvailable) {
        # Simulate a game's native borderless fullscreen transition on our own helper.
        $null = Invoke-Moon workspace 1
        $state = Invoke-Moon query world
        $nativeId = [long]$state.focused
        $nativeHandle = [IntPtr]$nativeId
        Wait-Until -Description "native fullscreen fixture foreground must be owned helper $nativeId" -Seconds 5 -Condition {
            [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $nativeId
        }
        $originalStyle = [MoonIntegrationNative]::GetWindowStyle($nativeHandle, -16)
        $nativeMonitor = @($state.monitors | Where-Object { $_.id -eq $state.active_monitor })[0]
        $beforeNative = [MoonIntegrationNative]::Frame($nativeId)
        try {
            $borderless = [IntPtr](($originalStyle.ToInt64() -band (-bnot [long]0x00CF0000)) -bor [long]2147483648)
            [void][MoonIntegrationNative]::SetWindowStyle($nativeHandle, -16, $borderless)
            $positioned = [MoonIntegrationNative]::SetWindowPos($nativeHandle, [IntPtr]::Zero, $nativeMonitor.bounds.x, $nativeMonitor.bounds.y, $nativeMonitor.bounds.width, $nativeMonitor.bounds.height, 0x24)
            if (!$positioned) { throw "Native fullscreen placement failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
            $probe = [pscustomobject]@{ id=$nativeId; foreground=[MoonIntegrationNative]::GetForegroundWindow().ToInt64(); style=[MoonIntegrationNative]::GetWindowStyle($nativeHandle,-16).ToInt64(); frame=[MoonIntegrationNative]::Frame($nativeId); bounds=$nativeMonitor.bounds }
            [IO.File]::WriteAllText((Join-Path $testDirectory 'native-fullscreen-probe.json'),($probe | ConvertTo-Json -Depth 8),$utf8)
            Wait-Until -Description 'native fullscreen presenter is attributed to its monitor' -Condition {
                $observation = Invoke-Moon query world
                $presenter = $observation.fullscreen_presenters.PSObject.Properties[[string]$nativeMonitor.id]
                [bool]$observation.native_fullscreen -and $null -ne $presenter -and $presenter.Value -eq $nativeId
            }
            $nativeState = Invoke-Moon query world
            if ($nativeState.windows.PSObject.Properties[[string]$nativeId].Value.fullscreen) { throw 'Native fullscreen incorrectly changed the manual fullscreen flag' }
            Assert-Placements
        } finally {
            [void][MoonIntegrationNative]::SetWindowStyle($nativeHandle, -16, $originalStyle)
            [void][MoonIntegrationNative]::SetWindowPos($nativeHandle, [IntPtr]::Zero, $beforeNative.Left, $beforeNative.Top, ($beforeNative.Right-$beforeNative.Left), ($beforeNative.Bottom-$beforeNative.Top), 0x24)
        }
        Wait-Until -Description 'native fullscreen exit returns to tiling' -Condition {
            $observation = Invoke-Moon query world
            !$observation.native_fullscreen -and
                $null -eq $observation.fullscreen_presenters.PSObject.Properties[[string]$nativeMonitor.id]
        }
        Assert-Placements
        Record-Pass 'native borderless fullscreen preserves manual state'
    }

    $null = Invoke-Moon move-to-workspace 2 --follow
    Assert-Placements
    $visibleAfterMove = @(Invoke-Moon query windows | Where-Object visible).Count
    if ($visibleAfterMove -ne 1) { throw "Move-and-follow did not isolate destination workspace (visible=$visibleAfterMove)" }
    $null = Invoke-Moon workspace 1
    Assert-Placements
    if (@(Invoke-Moon query windows | Where-Object visible).Count -ne 3) { throw 'Switching to workspace 1 did not restore its three windows' }
    Record-Pass 'workspace cloak and uncloak after move-and-follow'

    $beforeGap = (Invoke-Moon query config).gaps.inner
    [IO.File]::WriteAllText($configFile, "config-version=1`n[gaps]`ninnre=99`n", $utf8)
    $null = Invoke-Moon reload
    Wait-Until -Description 'invalid reload surfaces an error' -Condition { [bool](Invoke-Moon query stats).last_error }
    $reloadError = (Invoke-Moon query stats).last_error
    if ($reloadError -notmatch 'config with spaces\.toml' -or $reloadError -notmatch 'line 3' -or $reloadError -notmatch 'unknown field.*innre' -or $reloadError -notmatch 'expected.*inner.*outer') {
        throw "Reload error omitted the file, line, invalid field or expected spelling: $reloadError"
    }
    if ((Invoke-Moon query config).gaps.inner -ne $beforeGap) { throw 'Invalid configuration replaced the last good configuration' }
    $newGap = $beforeGap + 4
    [IO.File]::WriteAllText($configFile, "config-version=1`n[gaps]`ninner=$newGap`n", $utf8)
    $null = Invoke-Moon reload
    Wait-Until -Description 'valid reload changes gaps' -Condition { (Invoke-Moon query config).gaps.inner -eq $newGap }
    Assert-Placements
    Record-Pass 'invalid reload preserves state and valid reload applies'

    $beforeRestart = State-Signature
    [IO.File]::WriteAllText((Join-Path $testDirectory 'before-restart.json'), $beforeRestart, $utf8)
    $oldOwner = (Read-Recovery).owner
    $null = Invoke-Moon restart
    Wait-Until -Description 'new process adopts restart journal' -Condition {
        $record = Read-Recovery
        if ($record.owner -eq $oldOwner) { return $false }
        $script:ownedDaemon = $record.owner
        return (Invoke-Moon query stats).managed_windows -eq 4
    }
    $afterRestart = State-Signature
    [IO.File]::WriteAllText((Join-Path $testDirectory 'after-restart.json'), $afterRestart, $utf8)
    if ($afterRestart -ne $beforeRestart) { throw 'Restart changed workspace layout or focus' }
    Assert-Placements
    Record-Pass 'restart preserves workspace trees focus and exact frames'

    $null = Invoke-Moon workspace 2
    $destinationWindows=@(Invoke-Moon query windows | Where-Object visible)
    if ($destinationWindows.Count -ne 1) {throw 'Expected one owned window on the destination workspace.'}
    $closing=[long]$destinationWindows[0].id
    Assert-HelperIdentity $closing
    Assert-Placements
    if ($foregroundAvailable) {
        Wait-Until -Seconds 5 -Description 'destination helper receives native and logical focus before close' -Condition {
            [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $closing -and
                (Invoke-Moon query world).focused -eq $closing
        }
        $null = Invoke-Moon close
    } elseif (![MoonIntegrationNative]::PostMessageW([IntPtr]$closing,0x10,[IntPtr]::Zero,[IntPtr]::Zero)) {
        throw [ComponentModel.Win32Exception]::new()
    }
    Wait-Until -Description 'the selected window closes and disappears from the world' -Condition {
        ![MoonIntegrationNative]::IsWindow([IntPtr]$closing) -and (Invoke-Moon query stats).managed_windows -eq 3
    }
    $null = Invoke-Moon workspace 1
    Assert-Placements
    Record-Pass 'window close reflows survivors'

    $survivors = @((Invoke-Moon query desktop).windows | Where-Object { $_.state.can_group -and $_.state.visible })
    if ($survivors.Count -lt 2) { throw 'Need two surviving tiles for the grouped recovery check.' }
    foreach ($tile in $survivors) { Assert-HelperIdentity ([long]$tile.id) }
    $null = Invoke-Moon window $survivors[0].id group-with $survivors[1].id
    Assert-Placements
    $null = Invoke-Moon workspace 2
    Assert-Placements
    Wait-Until -Description 'background checkpoint reaches the committed world before snapshotting' -Condition {
        $record = Read-Recovery
        return $record.world.revision -eq (Invoke-Moon query world).revision
    }
    $crashJournal = Read-RecoveryBytes
    $beforeKill = State-Signature
    $killWatch = [Diagnostics.Stopwatch]::StartNew()
    Stop-Process -Id $ownedDaemon -Force
    $ownedDaemon = $null
    Wait-Until -Description 'watchdog restores every surviving helper window' -Condition { Test-OriginalsRestored }
    $killWatch.Stop()
    if ($killWatch.ElapsedMilliseconds -gt 1000) { throw "Watchdog recovery exceeded one-second budget: $($killWatch.ElapsedMilliseconds) ms" }
    Record-Pass 'forced kill watchdog restores all windows within one second'

    Wait-Until -Description 'previous daemon and watchdog have exited' -Condition { @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0 }
    [IO.File]::WriteAllBytes($journalFile, $crashJournal)
    $backgroundResume = Invoke-Moon -TimeoutSeconds 20 start --background --resume --only testwin --no-hook --config $configFile
    $ownedDaemon = [int]$backgroundResume.process_id
    if ((State-Signature) -ne $beforeKill) { throw 'Background resume discarded the saved workspace layout' }
    Assert-Placements
    $null = Invoke-Moon workspace 1
    Assert-Placements
    $resumedTabs = @((Invoke-Moon query desktop).windows | Where-Object { $_.PSObject.Properties['state'] -and $_.state.PSObject.Properties['tab'] })
    if ($resumedTabs.Count -ne 2 -or @($resumedTabs | Where-Object { $_.state.tab.selected }).Count -ne 1) {
        throw 'Restart failed to restore the tab group.'
    }
    Record-Pass 'watchdog restores every group member and background resume restores the selected tab'
    $null = Invoke-Moon exit
    Wait-Until -Description 'background resumed daemon restores on exit' -Condition { Test-OriginalsRestored }
    $ownedDaemon = $null
    Record-Pass 'background resume adopts saved state and restores on exit'

    # Recreate a recoverable interrupted restart, then make IPC startup fail.
    # Every HWND in this journal belongs to our still-running helper process.
    Wait-Until -Description 'previous daemon and watchdog have exited' -Condition { @(Get-Process -Name moon -ErrorAction SilentlyContinue).Count -eq 0 }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try { $pipeName = [MoonExtensionIdentity]::PipeName($identity.Token) } finally { $identity.Dispose() }
    $blocker = New-Object IO.Pipes.NamedPipeServerStream($pipeName, [IO.Pipes.PipeDirection]::InOut, 1, [IO.Pipes.PipeTransmissionMode]::Byte, [IO.Pipes.PipeOptions]::Asynchronous)
    try {
        $parked = [MoonIntegrationNative]::Windows([uint32]$helper.Id)[0]
        $original = $originals[[string]$parked]
        [IO.File]::WriteAllBytes($journalFile, $crashJournal)
        if (![MoonIntegrationNative]::SetWindowPos([IntPtr]$parked, [IntPtr]::Zero, -32000, -32000, ($original.Right-$original.Left), ($original.Bottom-$original.Top), 0x14)) { throw 'Could not park the owned failure-injection window' }
        $startupError = $null
        try { $null = Invoke-Moon -TimeoutSeconds 20 start --resume --only testwin --no-hook --config $configFile }
        catch { $startupError = $_.Exception.Message }
        if (!$startupError) { throw 'Conflicting pipe unexpectedly permitted resumed startup' }
        if ($startupError -notmatch '0x80070005|[Aa]ccess.*denied|pipe') { throw "Startup failed outside the intended IPC collision: $startupError" }
        [IO.File]::WriteAllText((Join-Path $testDirectory 'startup-failure.txt'), $startupError, $utf8)
        Wait-Until -Description 'failed resumed startup restores original frames and removes journal' -Condition { Test-OriginalsRestored }
        Record-Pass 'failed resumed startup restores its inherited recovery journal'
    } finally { $blocker.Dispose() }
} catch {
    $failure = $_
    if (Test-Path $journalFile) { [IO.File]::WriteAllBytes((Join-Path $testDirectory 'recovery-at-failure.json'), (Read-RecoveryBytes)) }
    if ($helper) {
        $nativeFailure = @([MoonIntegrationNative]::Windows([uint32]$helper.Id) | ForEach-Object {
            [pscustomobject]@{ id=$_; frame=[MoonIntegrationNative]::Frame($_); cloak=[MoonIntegrationNative]::Cloaked($_); original=$originals[[string]$_] }
        })
        [IO.File]::WriteAllText((Join-Path $testDirectory 'native-at-failure.json'), ($nativeFailure | ConvertTo-Json -Depth 8), $utf8)
    }
    if ($ownedDaemon) {
        foreach ($query in @('world','windows','stats','transactions')) {
            try { [IO.File]::WriteAllText((Join-Path $testDirectory ($query+'.json')), ((Invoke-Moon query $query) | ConvertTo-Json -Depth 64), $utf8) } catch { }
        }
    }
    $results.Add([pscustomobject]@{ name='integration failure'; passed=$false; error=$failure.Exception.Message; at=[DateTime]::UtcNow.ToString('o') })
    throw $failure
} finally {
    $cleanupDaemon = if ($ownedDaemon) { Get-Process -Id $ownedDaemon -ErrorAction SilentlyContinue }
    $ownerPath = if ($ProtectedCompanion) { $ProtectedCompanion } else { $MoonPath }
    if ($cleanupDaemon -and [string]::Equals($cleanupDaemon.Path, $ownerPath, [StringComparison]::OrdinalIgnoreCase)) {
        try {
            try { $null = Invoke-Moon exit } catch { Write-Warning $_.Exception.Message }
            if (!$cleanupDaemon.WaitForExit(5000)) {
                $cleanupDaemon.Kill()
                if (!$cleanupDaemon.WaitForExit(5000)) { Write-Warning 'Owned daemon remained alive after forced cleanup.' }
            }
        } catch { Write-Warning $_.Exception.Message }
    }
    if ($helper -and (!$ownedDaemon -or !(Get-Process -Id $ownedDaemon -ErrorAction SilentlyContinue))) {
        try { $null = Invoke-Moon -TimeoutSeconds 10 restore } catch { Write-Warning $_.Exception.Message }
    }
    if ($helper -and !$helper.HasExited) {
        try {
            $helper.Kill()
            if (!$helper.WaitForExit(5000)) { Write-Warning 'Owned helper remained alive after cleanup.' }
        } catch { Write-Warning $_.Exception.Message }
    }
    if (Test-Path (Join-Path $env:LOCALAPPDATA 'moon\moon.log')) {
        Copy-Item -LiteralPath (Join-Path $env:LOCALAPPDATA 'moon\moon.log') -Destination (Join-Path $testDirectory 'daemon.log')
    }
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $ReportPath))
    [IO.File]::WriteAllText($ReportPath, ($results | ConvertTo-Json -Depth 12), $utf8)
    $evidenceDirectory = Join-Path (Join-Path (Split-Path -Parent $ReportPath) 'integration-logs') (Split-Path -Leaf $testDirectory)
    [void][IO.Directory]::CreateDirectory($evidenceDirectory)
    Get-ChildItem -LiteralPath $testDirectory -File | Copy-Item -Destination $evidenceDirectory -Force
    Write-Host "Integration report: $ReportPath"
    Write-Host "Retained evidence: $evidenceDirectory"
    Write-Host "Process logs: $testDirectory"
}
