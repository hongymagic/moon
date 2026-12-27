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

# Dismiss only the disposable image's first-logon hosts. Never click
# through a privacy screen, change a policy or send a global keystroke.
$brokers = @(Get-ImageProcess UserOOBEBroker)
if ($brokers.Count) {
    $hosts = @(Get-ImageProcess WWAHost)
    foreach ($item in ($brokers + $hosts)) {
        if ($item.HasExited) { continue }
        Write-Host "Dismissing first-logon host $($item.ProcessName)"
        $item.Kill()
        if (!$item.WaitForExit(5000)) { throw 'First-logon host did not exit.' }
    }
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
Add-Type -Namespace MoonCI -Name StartMenu -MemberDefinition @'
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindow(string cls,string title);
    [DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("dwmapi.dll")]
    static extern int DwmGetWindowAttribute(IntPtr hwnd,uint attribute,out uint value,int size);
    [DllImport("user32.dll")]
    static extern bool PostMessageW(IntPtr hwnd,uint message,IntPtr wp,IntPtr lp);
    public static void Dismiss(uint owner) {
        IntPtr window = FindWindow("Windows.UI.Core.CoreWindow","Start");
        uint pid,cloak;
        if (window!=IntPtr.Zero && GetWindowThreadProcessId(window,out pid)!=0 &&
            pid==owner && DwmGetWindowAttribute(window,14,out cloak,4)==0 && cloak==0)
            PostMessageW(window,0x0010,IntPtr.Zero,IntPtr.Zero);
    }
'@
foreach ($item in (Get-Process -Name StartMenuExperienceHost -ErrorAction SilentlyContinue)) {
    if ($item.SessionId -eq $session) { [MoonCI.StartMenu]::Dismiss($item.Id) }
}
Write-Host "Prepared the hosted Arm64 desktop in session $session."
