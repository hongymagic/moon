# Older windows-11-arm images can start tests behind first-sign-in windows.
# https://github.com/actions/runner-images/issues/14069
[CmdletBinding()]
param()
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
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls,string title);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("dwmapi.dll")]
    static extern int DwmGetWindowAttribute(IntPtr hwnd,uint attribute,out uint value,int size);
    [DllImport("user32.dll")]
    static extern bool PostMessageW(IntPtr hwnd,uint message,IntPtr wp,IntPtr lp);
    public static uint Owner(bool center) {
        var point=new Point { x=GetSystemMetrics(0)/2, y=GetSystemMetrics(1)/2 };
        var hwnd=center ? WindowFromPoint(point) : GetForegroundWindow();
        uint pid;
        return hwnd!=IntPtr.Zero && GetWindowThreadProcessId(hwnd,out pid)!=0 ? pid : 0;
    }
    public static void Dismiss(uint owner) {
        IntPtr window = FindWindow("Windows.UI.Core.CoreWindow","Start");
        uint pid,cloak;
        if (window!=IntPtr.Zero && GetWindowThreadProcessId(window,out pid)!=0 &&
            pid==owner && DwmGetWindowAttribute(window,14,out cloak,4)==0 && cloak==0)
            PostMessageW(window,0x0010,IntPtr.Zero,IntPtr.Zero);
    }
'@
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
# A visible Start menu can intercept hit tests even after the broker exits.
# Address its own window, never the process that happens to be foreground.
foreach ($item in (Get-Process -Name StartMenuExperienceHost -ErrorAction SilentlyContinue)) {
    if ($item.SessionId -eq $session) { [MoonCI.Desktop]::Dismiss($item.Id) }
}
Write-DesktopOwners
Write-Host "Prepared the hosted Arm64 desktop in session $session."
