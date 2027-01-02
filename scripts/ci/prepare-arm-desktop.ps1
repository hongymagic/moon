# Older windows-11-arm images can start tests behind first-sign-in windows.
# https://github.com/actions/runner-images/issues/14069
[CmdletBinding()]
param([switch]$BeforeInput)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'require-hosted-desktop.ps1')
if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'Arm64') {
    throw 'This preparation is specific to Windows on Arm.'
}
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
function Get-ImageProcess([string]$Name) {
    Get-Process -Name $Name -ErrorAction SilentlyContinue | Where-Object {
        $_.SessionId -eq $session -and $_.Path -and
            $_.Path.StartsWith("$env:SystemRoot\System32\", [StringComparison]::OrdinalIgnoreCase)
    }
}

Add-Type -Namespace MoonCI -Name Desktop -MemberDefinition @'
    [DllImport("user32.dll")]
    static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    static extern int GetSystemMetrics(int index);
    [StructLayout(LayoutKind.Sequential)]
    struct Point { public int x,y; }
    [DllImport("user32.dll")]
    static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")]
    static extern IntPtr GetAncestor(IntPtr hwnd,uint flags);
    [DllImport("user32.dll")]
    static extern bool ShowWindowAsync(IntPtr hwnd,int command);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("user32.dll")]
    static extern bool PostMessageW(IntPtr hwnd,uint message,IntPtr wp,IntPtr lp);
    static IntPtr Probe(bool center) {
        var point=new Point { x=GetSystemMetrics(0)/2, y=GetSystemMetrics(1)/2 };
        return center ? GetAncestor(WindowFromPoint(point),2) : GetForegroundWindow(); // GA_ROOT
    }
    public static uint Owner(bool center) {
        var hwnd=Probe(center);
        uint pid;
        return hwnd!=IntPtr.Zero && GetWindowThreadProcessId(hwnd,out pid)!=0 ? pid : 0;
    }
    public static bool MinimizePrompt(uint owner, IntPtr window) {
        uint pid;
        return window!=IntPtr.Zero && window==GetForegroundWindow() &&
            GetWindowThreadProcessId(window,out pid)!=0 && pid==owner &&
            ShowWindowAsync(window,6); // SW_MINIMIZE
    }
    public static void Dismiss(bool center,uint owner,bool minimize) {
        var hwnd=Probe(center);
        uint pid;
        if(hwnd==IntPtr.Zero || GetWindowThreadProcessId(hwnd,out pid)==0 || pid!=owner) return;
        if(minimize) ShowWindowAsync(hwnd,6); // SW_MINIMIZE
        else PostMessageW(hwnd,0x0010,IntPtr.Zero,IntPtr.Zero); // WM_CLOSE
    }
'@
# An Arm64 image can relaunch the WSL update prompt during an input test.
# https://github.com/actions/runner-images/issues/14264
function Get-RunnerUpdate {
    Get-CimInstance -ClassName Win32_Process -Filter "Name='wsl.exe' AND SessionId=$session" -OperationTimeoutSec 5 -Property CommandLine,ExecutablePath,CreationDate |
        Where-Object {
            $_.CreationDate -is [DateTime] -and $_.ExecutablePath -eq "$env:SystemRoot\System32\wsl.exe" -and
            $_.CommandLine -match '\s--update\s+--confirm\s+--prompt-before-exit\s*$'
        } | Sort-Object CreationDate -Descending | Select-Object -First 1
}
function Wait-RunnerDesktop {
    $update = Get-RunnerUpdate
    if (!$update) {
        Write-Host 'No WSL update prompt detected.'
        return
    }
    # Start the next group of tests just after a prompt opens. Never change
    # focus during a test, stop the updater or send input to the prompt.
    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    while ($elapsed.Elapsed.TotalSeconds -lt 100) {
        if ($update -and ([DateTime]::UtcNow - $update.CreationDate.ToUniversalTime()).TotalSeconds -lt 8) {
            $owner = [MoonCI.Desktop]::Owner($false)
            $terminal = if ($owner) { Get-Process -Id $owner -ErrorAction SilentlyContinue }
            if ($terminal -and $terminal.SessionId -eq $session -and
                $terminal.ProcessName -eq 'WindowsTerminal' -and
                $terminal.MainWindowTitle -eq $update.ExecutablePath -and
                [MoonCI.Desktop]::MinimizePrompt($owner,$terminal.MainWindowHandle)) {
                Write-Host "Minimized the WSL update prompt before input tests after $($elapsed.ElapsedMilliseconds) ms."
                Start-Sleep -Milliseconds 500
                return
            }
        }
        Start-Sleep -Milliseconds 500
        $update = Get-RunnerUpdate
    }
    Write-Host 'No new WSL update prompt appeared. Continuing with the usual foreground checks.'
}
if ($BeforeInput) {
    Wait-RunnerDesktop
    return
}
function Write-DesktopOwners {
    foreach ($center in $false,$true) {
        $owner = [MoonCI.Desktop]::Owner($center)
        $processName = if ($owner) { Get-Process -Id $owner -ErrorAction SilentlyContinue | Select-Object -ExpandProperty ProcessName }
        $probe = if ($center) { 'Center hit test' } else { 'Foreground' }
        Write-Host "$probe owner = $processName ($owner)"
    }
}
Write-DesktopOwners
# The broker can exit while its full-screen privacy window remains. Look
# for the covering host independently. Never accept the privacy prompt or
# change system policy. Restrict process cleanup to the disposable image.
$brokers = @(Get-ImageProcess UserOOBEBroker)
$hosts = @(Get-ImageProcess WWAHost | Where-Object {
    $brokers.Count -or $_.Id -eq [MoonCI.Desktop]::Owner($false) -or $_.Id -eq [MoonCI.Desktop]::Owner($true)
})
foreach ($item in ($brokers + $hosts)) {
    if ($item.HasExited) { continue }
    Write-Host "Dismissing first-logon host $($item.ProcessName)"
    $item.Kill()
    if (!$item.WaitForExit(5000)) { throw 'First-logon host did not exit.' }
}
foreach ($name in 'SystemPropertiesPerformance','SystemPropertiesAdvanced') {
    foreach ($item in (Get-ImageProcess $name)) {
        if (!$item.HasExited -and $item.MainWindowHandle -ne [IntPtr]::Zero) {
            [void]$item.CloseMainWindow()
        }
    }
}
# Removing the privacy host can reveal Start, Search or the image's WSL
# update console. Let the shell settle before starting testwin. Never send
# global keys or stop an update. Recheck ownership at the native call.
$quiet = 0
for ($attempt=0; $attempt -lt 20 -and $quiet -lt 3; $attempt++) {
    Start-Sleep -Milliseconds 200
    $quiet++
    foreach ($center in $false,$true) {
        $owner = [MoonCI.Desktop]::Owner($center)
        if (!$owner) { continue }
        $item = Get-Process -Id $owner -ErrorAction SilentlyContinue
        if (!$item -or $item.SessionId -ne $session -or $item.ProcessName -notin @('wsl','StartMenuExperienceHost','SearchHost')) { continue }
        if ($quiet) { Write-Host "Clearing $($item.ProcessName) from the runner desktop." }
        $quiet = 0
        [MoonCI.Desktop]::Dismiss($center,$owner,($item.ProcessName -eq 'wsl'))
    }
}
Write-DesktopOwners
Write-Host "Prepared the hosted Arm64 desktop in session $session."
