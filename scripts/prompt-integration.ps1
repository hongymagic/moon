[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BuildDirectory,
    [Parameter(Mandatory)][string]$ReportPath,
    [switch]$AllowBackgroundDesktop
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'install-common.ps1')
. (Join-Path $PSScriptRoot 'test-window-foreground.ps1')
$moon = (Resolve-Path (Join-Path $BuildDirectory 'moon.exe')).ProviderPath
$binary = (Resolve-Path (Join-Path $BuildDirectory 'testwin.exe')).ProviderPath
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
if (@(Get-Process moon,testwin,glazewm,komorebi,1Password -ErrorAction SilentlyContinue | Where-Object SessionId -eq $session).Count -or
    (Test-Path (Join-Path $env:LOCALAPPDATA "moon\journal-v1-session$session.json"))) {
    throw 'Prompt integration requires an unused Windows desktop.'
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class MoonPromptFixture {
    delegate bool Visit(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr GetProp(IntPtr window, string name);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendMessageTimeout(IntPtr window, uint msg, UIntPtr wp, IntPtr lp, uint flags, uint timeout, out UIntPtr result);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int attr, out int value, int size);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct Key {public ushort Vk, Scan; public uint Flags, Time; public UIntPtr Extra;}
    [StructLayout(LayoutKind.Sequential)] struct Mouse {public int X,Y; public uint Data,Flags,Time; public UIntPtr Extra;}
    [StructLayout(LayoutKind.Explicit)] struct Value {[FieldOffset(0)] public Key Key; [FieldOffset(0)] public Mouse Mouse;}
    [StructLayout(LayoutKind.Sequential)] struct Input {public uint Type; public Value Value;}
    public static ulong KeyPairs(long id, uint owner, int token) {
        var window = new IntPtr(id);
        uint pid;
        if (GetWindowThreadProcessId(window,out pid)==0 || pid!=owner || GetProp(window,"MoonTest.PromptRun").ToInt64()!=token)
            throw new InvalidOperationException("Synthetic window identity changed.");
        UIntPtr result;
        if (SendMessageTimeout(window,0x805d,UIntPtr.Zero,IntPtr.Zero,3,3000,out result)==IntPtr.Zero)
            throw new InvalidOperationException("Synthetic window did not answer.");
        return result.ToUInt64();
    }
    public static void PressF24(long id, uint owner, int token) {
        var h = new IntPtr(id);
        uint pid;
        if (GetForegroundWindow()!=h || GetWindowThreadProcessId(h,out pid)==0 || pid!=owner ||
            GetProp(h,"MoonTest.PromptRun").ToInt64()!=token)
            throw new InvalidOperationException("F24 requires this run's synthetic foreground.");
        var down = new Input { Type=1, Value=new Value { Key=new Key { Vk=0x87 } } };
        var up = new Input { Type=1, Value=new Value { Key=new Key { Vk=0x87, Flags=2 } } };
        var count = SendInput(2,new[]{down,up},Marshal.SizeOf(typeof(Input)));
        if (count==1) SendInput(1,new[]{up},Marshal.SizeOf(typeof(Input)));
        if (count!=2) throw new InvalidOperationException("Could not send the synthetic F24 pair.");
    }
    public static long Find(uint owner, int token, int number) {
        long found = 0;
        EnumWindows((window, unused) => {
            uint pid;
            if (GetWindowThreadProcessId(window, out pid) == 0 || pid != owner ||
                GetProp(window, "MoonTest.PromptRun").ToInt64() != token) return true;
            var text = new StringBuilder(64);
            GetWindowText(window, text, text.Capacity);
            if (text.ToString() != "moon test window " + number) return true;
            found = window.ToInt64();
            return false;
        }, IntPtr.Zero);
        return found;
    }
    public static bool Presented(long id) {
        var window = new IntPtr(id);
        int cloak;
        Rect r;
        return IsWindowVisible(window) && DwmGetWindowAttribute(window, 14, out cloak, 4) == 0 &&
            cloak == 0 && GetWindowRect(window, out r) && r.Right > -30000 && r.Bottom > -30000;
    }
}
'@
$directory = Join-Path ([IO.Path]::GetTempPath()) ('moon-prompt-' + [guid]::NewGuid().ToString('N'))
$null = [IO.Directory]::CreateDirectory($directory)
$config = Join-Path $directory 'config.toml'
$history = [IO.Path]::ChangeExtension($config, 'app-workspaces-v1.json')
$runToken = Get-Random -Minimum 1 -Maximum ([int]::MaxValue)
$helpers = [Collections.Generic.List[Diagnostics.Process]]::new()
$checks = [Collections.Generic.List[string]]::new()
$daemonId = 0
$launchAttempted = $false
$interactive = $false
$failure = $null
$cleanupFailure = $null
$utf8 = [Text.UTF8Encoding]::new($false)
function Query([string]$name) { Invoke-MoonRpc query $name -DevelopmentPath $moon }
function Switch-Workspace([int]$number) {
    $null = Invoke-MoonRpc command -Commands @("workspace $number") -DevelopmentPath $moon
    Wait-MoonCondition -Description "stable workspace $number" -Condition {
        $world = Query world
        $active = $world.active.PSObject.Properties[[string]$world.active_monitor].Value
        $handoff = (Query stats).workspace_handoff
        $world.workspaces[$active].name -eq [string]$number -and !$handoff.pending -and !$handoff.retry
    }
}
function Start-Fixture([string]$role, [string]$image, [int]$count) {
    $path = Join-Path $directory "$image.exe"
    [IO.File]::Copy($binary, $path)
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $path
    $start.UseShellExecute = $false
    $start.ArgumentList.Add([string]$count)
    $start.Environment['MOON_TESTWIN_PROMPT_ROLE'] = $role
    $start.Environment['MOON_TESTWIN_PROMPT_RUN'] = [string]$runToken
    $child = [Diagnostics.Process]::Start($start)
    $helpers.Add($child)
    Wait-MoonCondition -Description "native $role fixture" -Condition {
        [MoonPromptFixture]::Find($child.Id, $runToken, $count) -ne 0
    }
    $child
}
function Prompt-Action([long]$id, $process, [int]$action) {
    if (![MoonTestForeground]::Request($id, $process.Id, 0x8063, $action)) {
        throw "The synthetic dialog refused action $action."
    }
}
function Confirm-PromptInput([long]$id, $process) {
    if (!$interactive) { return }
    Wait-MoonCondition -Description 'credential prompt owns its input policy' -Condition {
        (Query stats).credential_prompt_foreground -eq $id
    }
    $before = [MoonPromptFixture]::KeyPairs($id,$process.Id,$runToken)
    [MoonPromptFixture]::PressF24($id,$process.Id,$runToken)
    Wait-MoonCondition -Description 'both F24 events reach the synthetic prompt' -Condition {
        [MoonPromptFixture]::KeyPairs($id,$process.Id,$runToken) -eq ($before + 4294967297) -and !(Query world).paused
    }
}
function Confirm-State([int]$workspace, [long]$expectedFocus, [long]$visiblePrompt = 0) {
    $world = Query world
    $active = $world.active.PSObject.Properties[[string]$world.active_monitor].Value
    $v = $world.windows.PSObject.Properties[[string]$vault]
    $b = $world.windows.PSObject.Properties[[string]$browser]
    if (!$v -or !$b -or $world.workspaces[$v.Value.workspace].name -ne '1' -or
        $world.workspaces[$b.Value.workspace].name -ne '6' -or
        $world.workspaces[$active].name -ne [string]$workspace) { throw 'Prompt changed normal window assignments or the active workspace.' }
    foreach ($id in @($panel,$broker,$modal)) {
        if ($world.windows.PSObject.Properties[[string]$id]) { throw "A transient window was admitted to the layout ($id)." }
    }
    $saved = [IO.File]::ReadAllText($history) | ConvertFrom-Json
    if ($saved.'1password' -ne '1' -or $saved.credentialuibroker -ne '1') {
        throw 'An unlock interaction changed saved application workspace history.'
    }
    if ($visiblePrompt -and ![MoonPromptFixture]::Presented($visiblePrompt)) { throw 'The current-view prompt was hidden or parked.' }
    if ($interactive -and $expectedFocus -and [MoonTestForeground]::GetForegroundWindow().ToInt64() -ne $expectedFocus) {
        throw 'The native foreground changed during the prompt interaction.'
    }
    if ((Query stats).last_error) { throw "Daemon error: $((Query stats).last_error)" }
}
try {
    [IO.File]::WriteAllText($config,@'
config-version = 1
cursor-jump = false
workspace-animation = true
[bindings]
f24 = ["pause"]
[[rules]]
commands = ["ignore"]
matches = [{process = {not-regex = "(?i)^(1Password|CredentialUIBroker|MoonPromptBrowser)$"}}]
'@,$utf8)
    [IO.File]::WriteAllText($history,'{"1password":"1","credentialuibroker":"1","moonpromptbrowser":"6"}',$utf8)
    $vaultProcess = Start-Fixture vault 1Password 2
    $browserProcess = Start-Fixture browser MoonPromptBrowser 2
    $brokerProcess = Start-Fixture broker CredentialUIBroker 1
    $vault = [MoonPromptFixture]::Find($vaultProcess.Id,$runToken,1)
    $panel = [MoonPromptFixture]::Find($vaultProcess.Id,$runToken,2)
    $browser = [MoonPromptFixture]::Find($browserProcess.Id,$runToken,1)
    $modal = [MoonPromptFixture]::Find($browserProcess.Id,$runToken,2)
    $broker = [MoonPromptFixture]::Find($brokerProcess.Id,$runToken,1)
    $launchAttempted = $true
    $ready = (Invoke-MoonNative $moon @('start','--background','--hook','--config',$config)).Output | ConvertFrom-Json
    $daemonId = $ready.process_id
    Switch-Workspace 6
    Wait-MoonCondition -Description 'vault hidden and browser presented' -Condition {
        ![MoonPromptFixture]::Presented($vault) -and [MoonPromptFixture]::Presented($browser)
    }
    $interactive = Try-Set-MoonTestForeground $browser $browserProcess.Id
    if (!$interactive -and !$AllowBackgroundDesktop) { throw 'The interactive runner did not grant foreground to the browser fixture.' }
    Confirm-State 6 $browser

    foreach ($outcome in @('complete','cancel')) {
        if ($interactive) { Grant-MoonTestForeground $browserProcess.Id $vaultProcess.Id }
        Prompt-Action $panel $vaultProcess 1
        Wait-MoonCondition -Description 'current-view password panel' -Condition {
            [MoonPromptFixture]::Presented($panel) -and (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $panel)
        }
        Confirm-State 6 $panel $panel
        Confirm-PromptInput $panel $vaultProcess
        if ($outcome -eq 'complete') {
            if ($interactive) { Grant-MoonTestForeground $vaultProcess.Id $brokerProcess.Id }
            Prompt-Action $broker $brokerProcess 1
            Wait-MoonCondition -Description 'native broker on the invoking view' -Condition {
                [MoonPromptFixture]::Presented($broker) -and (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $broker)
            }
            Confirm-State 6 $broker $broker
            Confirm-PromptInput $broker $brokerProcess
            # Use a real workspace handoff while the synthetic human-verification UI is open.
            Switch-Workspace 7
            Confirm-State 7 $broker $broker
            Switch-Workspace 6
            Confirm-State 6 $broker $broker
            if ($interactive -and (Query stats).carousel_active) { throw 'An animation covered the authentication UI.' }
            Prompt-Action $broker $brokerProcess 2
            Wait-MoonCondition -Description 'broker returned control to the panel' -Condition {
                ![MoonPromptFixture]::Presented($broker) -and (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $panel)
            }
        }
        Prompt-Action $panel $vaultProcess $(if ($outcome -eq 'complete') { 2 } else { 3 })
        Wait-MoonCondition -Description "browser restored after $outcome" -Condition {
            ![MoonPromptFixture]::Presented($panel) -and (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $browser)
        }
        Confirm-State 6 $browser
        $checks.Add("$outcome on workspace 6 with the same panel HWND and vault on workspace 1")
    }
    if ($interactive) {
        Wait-MoonCondition -Description 'Moon observed the invoking browser after dismissal' -Condition {
            (Query games).observed_foreground -eq $browser
        }
        [MoonPromptFixture]::PressF24($browser,$browserProcess.Id,$runToken)
        Wait-MoonCondition -Description 'ordinary binding restored after prompt' -Condition { (Query world).paused }
        $null = Invoke-MoonRpc command -Commands @('pause') -DevelopmentPath $moon
        $checks.Add('bound F24 pairs passed to prompts and resumed in the browser')
    }
    Prompt-Action $modal $browserProcess 1
    Wait-MoonCondition -Description 'native owned dialog' -Condition { [MoonPromptFixture]::Presented($modal) }
    Confirm-State 6 $modal $modal
    Switch-Workspace 7
    Wait-MoonCondition -Description 'owner and ordinary dialog leave together' -Condition {
        ![MoonPromptFixture]::Presented($modal) -and ![MoonPromptFixture]::Presented($browser)
    }
    Switch-Workspace 6
    Wait-MoonCondition -Description 'owner and dialog return together' -Condition {
        [MoonPromptFixture]::Presented($modal) -and [MoonPromptFixture]::Presented($browser)
    }
    Prompt-Action $modal $browserProcess 3
    $checks.Add('ordinary modal follows its document across workspaces')
} catch {
    $failure = $_.Exception.Message
    throw
} finally {
    try {
        $stats = if ($launchAttempted) { Get-MoonDaemon -DevelopmentPath $moon }
        if ($stats) {
            if (($daemonId -and $stats.process_id -ne $daemonId) -or $stats.config_path -ine $config) { throw 'The fixture daemon identity changed.' }
            $daemonId = $stats.process_id
            $null = Invoke-MoonRpc lifecycle -LifecycleAction exit -DevelopmentPath $moon
            Wait-MoonCondition -Description 'fixture daemon exit' -Condition { !(Get-Process -Id $daemonId -ErrorAction SilentlyContinue) }
            $saved = [IO.File]::ReadAllText($history) | ConvertFrom-Json
            if ($saved.'1password' -ne '1' -or $saved.credentialuibroker -ne '1') { throw 'Persisted prompt history changed.' }
        } elseif ($daemonId) { throw 'The prompt fixture daemon exited unexpectedly.' }
    } catch {
        $cleanupFailure = $_.Exception.Message
        if (!$failure) { throw }
        Write-Warning "Prompt fixture cleanup: $cleanupFailure"
    } finally {
        foreach ($child in $helpers) {
            if (!$child.HasExited) { $child.Kill(); $child.WaitForExit() }
            $child.Dispose()
        }
        foreach ($file in [IO.Directory]::EnumerateFiles($directory)) { [IO.File]::Delete($file) }
        [IO.Directory]::Delete($directory)
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($ReportPath)))
        $report = [ordered]@{checks=$checks.ToArray();foreground_verified=$interactive;error=$failure;cleanup_error=$cleanupFailure}
        [IO.File]::WriteAllText($ReportPath,($report | ConvertTo-Json),$utf8)
        Write-Host ($report | ConvertTo-Json -Compress)
    }
}
