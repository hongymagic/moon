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
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll", EntryPoint="GetWindowLongW")] static extern uint GetWindowLong(IntPtr window, int index);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint relationship);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendMessageTimeout(IntPtr window, uint msg, UIntPtr wp, IntPtr lp, uint flags, uint timeout, out UIntPtr result);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int attr, out int value, int size);
    [DllImport("dwmapi.dll",EntryPoint="DwmGetWindowAttribute")] static extern int DwmFrame(IntPtr window, int attr, out Rect rect, int size);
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
    public static string Frame(long id) {
        var previous=SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (previous==IntPtr.Zero) throw new InvalidOperationException("Could not enter physical pixel coordinates.");
        try {
            Rect r;
            if(!GetWindowRect(new IntPtr(id),out r)) throw new InvalidOperationException("Fixture frame unavailable.");
            return String.Format("{0},{1},{2},{3}",r.Left,r.Top,r.Right,r.Bottom);
        } finally { SetThreadDpiAwarenessContext(previous); }
    }
    public static string VisibleFrame(long id) {
        Rect r;
        Marshal.ThrowExceptionForHR(DwmFrame(new IntPtr(id),9,out r,Marshal.SizeOf(typeof(Rect))));
        return String.Format("{0},{1},{2},{3}",r.Left,r.Top,r.Right-r.Left,r.Bottom-r.Top);
    }
    public static long Owner(long id) { return GetWindow(new IntPtr(id),4).ToInt64(); }
    public static uint FixtureProcess(long id, int token) {
        var h=new IntPtr(id);
        uint pid;
        return id!=0 && GetProp(h,"MoonTest.PromptRun").ToInt64()==token &&
            GetWindowThreadProcessId(h,out pid)!=0 ? pid : 0;
    }
    public static uint Style(long id, bool extended) { return GetWindowLong(new IntPtr(id),extended?-20:-16); }
    public static string ResizeQuitConfirmation(long id, uint owner, int token) {
        UIntPtr size;
        if (FixtureProcess(id,token)!=owner ||
            SendMessageTimeout(new IntPtr(id),0x8063,new UIntPtr(4),IntPtr.Zero,3,3000,out size)==IntPtr.Zero ||
            size==UIntPtr.Zero) throw new InvalidOperationException("The quit fixture did not report its accepted size.");
        ulong packed=size.ToUInt64();
        return (packed>>32)+","+((uint)packed);
    }
    public static bool PresentFirst(uint owner, int token) {
        long first=Find(owner,token,3), second=Find(owner,token,1);
        if (first==0 || second==0 || !SetWindowPos(new IntPtr(first),IntPtr.Zero,0,0,0,0,0x13)) return false;
        long found=0;
        EnumWindows((w,p) => {
            var id=w.ToInt64();
            if(id!=first && id!=second) return true;
            found=id;
            return false;
        },IntPtr.Zero);
        return found==first;
    }
    public static void Close(long id, uint owner, int token) {
        var window=new IntPtr(id);
        uint pid;
        UIntPtr result;
        if(GetWindowThreadProcessId(window,out pid)==0 || pid!=owner ||
            GetProp(window,"MoonTest.PromptRun").ToInt64()!=token ||
            SendMessageTimeout(window,0x10,UIntPtr.Zero,IntPtr.Zero,3,3000,out result)==IntPtr.Zero)
            throw new InvalidOperationException("Could not close the owned fixture window.");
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
$confirmations = [Collections.Generic.List[object]]::new()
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
function Get-ForegroundRole {
    $id = [MoonTestForeground]::GetForegroundWindow().ToInt64()
    if (!$id) { return 'no foreground window' }
    $owner = [MoonPromptFixture]::FixtureProcess($id,$runToken)
    foreach ($child in $helpers) {
        if ($child.Id -eq $owner) {
            foreach ($number in 1..3) {
                if ([MoonPromptFixture]::Find($owner,$runToken,$number) -eq $id) { return "$($child.ProcessName) fixture window $number" }
            }
        }
    }
    return 'outside fixture'
}
function Assert-FixtureForeground([long]$id, [string]$role) {
    if (!$interactive) { return }
    Wait-MoonCondition -Seconds 4 -Description "native foreground on $role" -Condition {
        if ([MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $id) { return $true }
        throw "Foreground is $(Get-ForegroundRole)."
    }
}
function Set-FixtureForeground([long]$id, $process, [string]$role) {
    if (!$interactive) { return }
    Wait-MoonCondition -Seconds 4 -Description "verified fixture activation of $role" -Condition {
        $foreground = [MoonTestForeground]::GetForegroundWindow().ToInt64()
        if ($foreground -eq $id) { return $true }
        $source = [MoonPromptFixture]::FixtureProcess($foreground,$runToken)
        if ($source -in $helpers.Id -and $source -ne $process.Id) {
            if (![MoonTestForeground]::Request($foreground,$source,0x8061,$process.Id)) { throw "Grant failed from $(Get-ForegroundRole)." }
        }
        # This activation mode uses SetForegroundWindow alone. It cannot send mouse input.
        if (![MoonTestForeground]::Request($id,$process.Id,0x8060,1)) { throw "Activation refused from $(Get-ForegroundRole)." }
        return [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $id
    }
}
function New-DocumentFixtureWindow([uint32]$kind) {
    if (![MoonTestForeground]::Request($document, $app.Id, 0x8065, $kind)) {
        throw 'The document application could not create a new top-level window.'
    }
    $number = if ($kind -eq 2) { 2 } else { 3 }
    $id = [MoonPromptFixture]::Find($app.Id, $runToken, $number)
    $expectedOwner = if ($kind -eq 5) { $document } else { 0 }
    if (!$id -or [MoonPromptFixture]::Owner($id) -ne $expectedOwner) { throw 'New fixture window has the wrong HWND owner.' }
    return $id
}
function Test-AppDialog($window) {
    $role = $window.PSObject.Properties['app_dialog']
    return $null -ne $role -and $role.Value
}
function Confirm-AppDialog([long]$id, [string]$workspace, [string]$naturalFrame) {
    Wait-MoonCondition -Description "unowned floating dialog on workspace $workspace at its original frame $naturalFrame" -Condition {
        $world = Query world
        $dialog = $world.windows.PSObject.Properties[[string]$id]
        $dialog -and (Test-AppDialog $dialog.Value) -and $dialog.Value.floating -and
            $world.workspaces[$dialog.Value.workspace].name -eq $workspace -and
            [MoonPromptFixture]::Presented($id) -and [MoonPromptFixture]::Frame($id) -eq $naturalFrame
    }
    $saved = [IO.File]::ReadAllText($history) | ConvertFrom-Json
    if ($saved.moondialogapp -ne '1') { throw 'The dialog overwrote its document application workspace history.' }
}
function Close-AppDialog([long]$id) {
    [MoonPromptFixture]::Close($id,$app.Id,$runToken)
    Wait-MoonCondition -Description 'destroyed app dialog leaves the desktop and Moon' -Condition {
        [MoonPromptFixture]::Find($app.Id,$runToken,3) -eq 0 -and !(Query world).windows.PSObject.Properties[[string]$id]
    }
}
function Format-VisibleRect($rect) { return '{0},{1},{2},{3}' -f $rect.x,$rect.y,$rect.width,$rect.height }
function Wait-DocumentLayout {
    # Visibility alone can catch an async move before DWM has the target
    # frame. Require the same settled tiles across a maintenance cycle.
    $stable = [Diagnostics.Stopwatch]::new()
    Wait-MoonCondition -Description 'both document frames match their committed tiles' -Condition {
        $report = Query report
        $changed = $false
        foreach ($doc in $docs) {
            $tile = @($report.windows | Where-Object id -eq $doc)
            if ($tile.Count -ne 1 -or $tile[0].suspended -or $tile[0].floating -or
                $tile[0].status -ne 'matched' -or !$tile[0].expected.visible -or
                ![MoonPromptFixture]::Presented($doc)) {
                $stable.Reset()
                throw "Document $doc has no settled visible tile. $($tile | ConvertTo-Json -Depth 6 -Compress)"
            }
            $frame = [MoonPromptFixture]::Frame($doc)
            if ($priorFrames[$doc] -ne $frame) { $changed = $true }
            $priorFrames[$doc] = $frame
        }
        if ($changed -or !$stable.IsRunning) { $stable.Restart() }
        $stable.ElapsedMilliseconds -ge 1000
    }
}
function Assert-DocumentFrames([string]$phase) {
    foreach ($doc in $docs) {
        $outer = [MoonPromptFixture]::Frame($doc)
        if ($outer -eq $priorFrames[$doc]) { continue }
        # Keep the first mismatch even if Windows or Moon repairs it later.
        $report = Query report
        $details = [ordered]@{
            phase=$phase; document=$doc; before=$priorFrames[$doc]; after=$outer
            revision=$report.revision; monitors=$report.monitors
            workspace_tiles=@($report.windows | Where-Object workspace -eq 1)
            recent=@($report.recent_transactions | Select-Object -Last 12)
        }
        throw "A tiled document moved or resized. $($details | ConvertTo-Json -Depth 8 -Compress)"
    }
}
function Confirm-ApplicationConfirmation([ValidateSet('layered','owned','quit')][string]$variant) {
    Assert-FixtureForeground $document 'the initiating document'
    Assert-DocumentFrames "before $variant"
    $kind = @{layered=4; owned=5; quit=6}[$variant]
    $owned = $variant -eq 'owned'
    $id = New-DocumentFixtureWindow $kind
    $frame = [MoonPromptFixture]::Frame($id)
    $hiddenStyle = [MoonPromptFixture]::Style($id,$false)
    $hiddenExtended = [MoonPromptFixture]::Style($id,$true)
    foreach ($doc in $docs) {
        if (![MoonPromptFixture]::IsWindowEnabled([IntPtr]$doc)) { throw 'A document was already disabled before the confirmation opened.' }
    }
    Prompt-Action $id $app 1
    $style = [MoonPromptFixture]::Style($id,$false)
    $extended = [MoonPromptFixture]::Style($id,$true)
    $expectedExtended = @{layered=0x00080108; owned=0x00080100; quit=0x00000108}[$variant]
    $observation = [pscustomobject]@{
        variant=$variant; owned=$owned; native_owner=[MoonPromptFixture]::Owner($id)
        pre_show_style=('0x{0:X8}' -f $hiddenStyle); pre_show_extended_style=('0x{0:X8}' -f $hiddenExtended)
        style=('0x{0:X8}' -f $style); extended_style=('0x{0:X8}' -f $extended); frame=$frame
        dialog_enabled=[MoonPromptFixture]::IsWindowEnabled([IntPtr]$id)
        document_style=('0x{0:X8}' -f [MoonPromptFixture]::Style($document,$false))
        document_extended_style=('0x{0:X8}' -f [MoonPromptFixture]::Style($document,$true))
        document_enabled=[MoonPromptFixture]::IsWindowEnabled([IntPtr]$document)
        sibling_enabled=[MoonPromptFixture]::IsWindowEnabled([IntPtr]$secondDocument)
        foreground_verified=$false; documents_reenabled=$false; resized_outer_frame=$null; resized_floating_rect=$null
    }
    $confirmations.Add($observation)
    # WinUI keeps caption and system-menu bits even after SetBorderAndTitleBar(true,false).
    # The overlapped windows have no popup, child, resize, minimize, or maximize flags.
    if (($hiddenStyle -band 0xD4CF0000L) -ne 0x04C80000 -or ($style -band 0xD4CF0000L) -ne 0x14C80000 -or
        ($hiddenExtended -band 0x080C0188) -ne $expectedExtended -or ($extended -band 0x080C0188) -ne $expectedExtended) {
        throw ('Unexpected confirmation style 0x{0:X8} and extended style 0x{1:X8}.' -f $style,$extended)
    }
    if ($variant -eq 'quit' -and ($observation.style -ne '0x14C80000' -or $observation.extended_style -ne '0x00000108' -or
        $observation.document_style -ne '0x14CF0000' -or $observation.document_extended_style -ne '0x00000100')) {
        throw "Fixture quit confirmation did not match the observed application: $($observation | ConvertTo-Json -Compress)"
    }
    Wait-MoonCondition -Description "$variant confirmation has its native input and document states" -Condition {
        [MoonPromptFixture]::Presented($id) -and [MoonPromptFixture]::IsWindowEnabled([IntPtr]$id) -and
            [MoonPromptFixture]::IsWindowEnabled([IntPtr]$document) -eq ($variant -eq 'quit') -and
            [MoonPromptFixture]::IsWindowEnabled([IntPtr]$secondDocument) -eq ($variant -ne 'layered') -and
            (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $id)
    }
    if (!$owned) { Confirm-AppDialog $id '1' $frame }
    $sampleMilliseconds = 500
    if ($variant -eq 'quit') {
        $edges = [int[]]$frame.Split(',')
        $frame = '{0},{1},{2},{3}' -f $edges[0],$edges[1],($edges[0]+304),($edges[1]+191)
        $resize = [ordered]@{
            expected_outer=$frame; outer=$null; dwm_before=[MoonPromptFixture]::VisibleFrame($id); dwm=$null
            managed=$false; floating=$false; suspended=$null; floating_rect=$null; info_rect=$null
            placement_count=0; placement_visible=$false; placement_rect=$null; samples=0
        }
        $observation | Add-Member -NotePropertyName resize_observation -NotePropertyValue $resize
        $timeline = [Collections.Generic.List[object]]::new()
        $observation | Add-Member -NotePropertyName resize_timeline -NotePropertyValue $timeline
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $trace = @{ signature=$null }
        $sample = {
            param([string]$phase)
            $resize.outer = [MoonPromptFixture]::Frame($id)
            $resize.dwm = [MoonPromptFixture]::VisibleFrame($id)
            $world = Query world
            $entry = $world.windows.PSObject.Properties[[string]$id]
            $resize.managed = $null -ne $entry
            $resize.floating = $entry -and $entry.Value.floating
            $resize.suspended = if ($entry) { $entry.Value.suspended }
            $resize.info_rect = if ($entry) { Format-VisibleRect $entry.Value.info.rect }
            $resize.floating_rect = if ($entry) { Format-VisibleRect $entry.Value.floating_rect }
            $placed = @(Query windows | Where-Object id -eq $id)
            $resize.placement_count = $placed.Count
            $resize.placement_visible = $placed.Count -eq 1 -and $placed[0].visible
            $resize.placement_rect = if ($placed.Count -eq 1) { Format-VisibleRect $placed[0].rect }
            $state = [ordered]@{
                outer=$resize.outer; dwm=$resize.dwm; info_rect=$resize.info_rect; floating_rect=$resize.floating_rect
                managed=$resize.managed; floating=$resize.floating; suspended=$resize.suspended
                app_dialog=($entry -and (Test-AppDialog $entry.Value))
                fullscreen=($entry -and $entry.Value.fullscreen)
                native_presenter=(@($world.fullscreen_presenters.PSObject.Properties | ForEach-Object Value) -contains $id)
                workspace=$(if ($entry) { $entry.Value.workspace })
                workspace_visible=($entry -and @($world.active.PSObject.Properties | ForEach-Object Value) -contains $entry.Value.workspace)
                monitors=@($world.monitors | ForEach-Object { '{0} bounds {1} work {2}' -f $_.id,(Format-VisibleRect $_.bounds),(Format-VisibleRect $_.work_area) })
                placement_count=$resize.placement_count; placement_visible=$resize.placement_visible; placement_rect=$resize.placement_rect
            }
            $signature = $state | ConvertTo-Json -Compress
            if (($phase -ne 'poll' -or $trace.signature -ne $signature) -and $timeline.Count -lt 24) {
                $trace.signature = $signature
                $timeline.Add([ordered]@{phase=$phase; elapsed_ms=$clock.ElapsedMilliseconds; world_revision=$world.revision
                    state=$state; recent_events=@(Query transactions | Select-Object -Last 8 -ExpandProperty event)})
            }
        }
        & $sample 'before_request'
        # The GUI thread returns the size it read before returning to its message loop.
        $resize.accepted_outer_size = [MoonPromptFixture]::ResizeQuitConfirmation($id,$app.Id,$runToken)
        & $sample 'after_request'
        Wait-MoonCondition -Description 'app-requested size reaches the native frame, floating rectangle and placement' -Condition {
            $resize.samples++
            & $sample 'poll'
            if ($resize.outer -eq $resize.expected_outer -and $resize.floating -and $resize.floating_rect -eq $resize.dwm -and
                $resize.placement_visible -and $resize.placement_rect -eq $resize.dwm) { return $true }
            throw ($resize | ConvertTo-Json -Compress)
        }
        $observation.resized_outer_frame = $frame
        $observation.resized_floating_rect = [MoonPromptFixture]::VisibleFrame($id)
        # Observe across the daemon's one-second maintenance cycle.
        $sampleMilliseconds = 1250
    }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        $world = Query world
        $entry = $world.windows.PSObject.Properties[[string]$id]
        if (($owned -and $entry) -or [MoonPromptFixture]::Frame($id) -ne $frame -or
            (($world.workspaces[0].tree | ConvertTo-Json -Depth 64 -Compress) -ne $priorTree)) { throw "The $variant confirmation changed native geometry or tiling." }
        if ($variant -eq 'quit' -and (!$entry -or !$entry.Value.floating -or
            (Format-VisibleRect $entry.Value.floating_rect) -ne $observation.resized_floating_rect)) { throw 'The app-requested floating rectangle reverted.' }
        Assert-DocumentFrames $variant
        if ($variant -eq 'quit') {
            foreach ($doc in $docs) {
                if (![MoonPromptFixture]::IsWindowEnabled([IntPtr]$doc)) { throw 'A document was disabled while the quit confirmation was open.' }
            }
        }
        if ($interactive -and [MoonTestForeground]::GetForegroundWindow().ToInt64() -ne $id) { throw "The $variant confirmation lost foreground to $(Get-ForegroundRole) before dismissal." }
        Start-Sleep -Milliseconds 40
    } while ($watch.ElapsedMilliseconds -lt $sampleMilliseconds)
    Prompt-Action $id $app 2
    Wait-MoonCondition -Description 'dismissing the confirmation re-enables documents and returns input' -Condition {
        ![MoonPromptFixture]::Presented($id) -and [MoonPromptFixture]::IsWindowEnabled([IntPtr]$document) -and
            [MoonPromptFixture]::IsWindowEnabled([IntPtr]$secondDocument) -and
            (!$interactive -or [MoonTestForeground]::GetForegroundWindow().ToInt64() -eq $document)
    }
    Close-AppDialog $id
    Assert-DocumentFrames "after $variant"
    $observation.foreground_verified = $interactive
    $observation.documents_reenabled = $true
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
matches = [{process = {not-regex = "(?i)^(1Password|CredentialUIBroker|MoonPromptBrowser|MoonDialogApp)$"}}]
'@,$utf8)
    [IO.File]::WriteAllText($history,'{"1password":"1","credentialuibroker":"1","moonpromptbrowser":"6","moondialogapp":"1"}',$utf8)
    $vaultProcess = Start-Fixture vault 1Password 2
    $browserProcess = Start-Fixture browser MoonPromptBrowser 2
    $brokerProcess = Start-Fixture broker CredentialUIBroker 1
    $app = Start-Fixture documents MoonDialogApp 1
    $document = [MoonPromptFixture]::Find($app.Id,$runToken,1)
    # The fixed overlapped WinUI-style dialog has no owner, popup style or modal-frame hint.
    $startupDialog = New-DocumentFixtureWindow 3
    $startupFrame = [MoonPromptFixture]::Frame($startupDialog)
    Prompt-Action $startupDialog $app 1
    if (![MoonPromptFixture]::PresentFirst($app.Id,$runToken)) { throw 'The fixture could not enumerate its startup dialog before its document.' }
    $vault = [MoonPromptFixture]::Find($vaultProcess.Id,$runToken,1)
    $panel = [MoonPromptFixture]::Find($vaultProcess.Id,$runToken,2)
    $browser = [MoonPromptFixture]::Find($browserProcess.Id,$runToken,1)
    $modal = [MoonPromptFixture]::Find($browserProcess.Id,$runToken,2)
    $broker = [MoonPromptFixture]::Find($brokerProcess.Id,$runToken,1)
    $launchAttempted = $true
    $ready = (Invoke-MoonNative $moon @('start','--background','--hook','--config',$config)).Output | ConvertFrom-Json
    $daemonId = $ready.process_id
    Confirm-AppDialog $startupDialog '1' $startupFrame
    Close-AppDialog $startupDialog
    $checks.Add('unowned fixed dialog enumerated before its document floats at its native startup frame')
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

    $browserFrame = [MoonPromptFixture]::Frame($browser)
    $dialog = New-DocumentFixtureWindow 1
    $naturalFrame = [MoonPromptFixture]::Frame($dialog)
    Prompt-Action $dialog $app 1
    Confirm-AppDialog $dialog '6' $naturalFrame
    if ([MoonPromptFixture]::Frame($browser) -ne $browserFrame) { throw 'The dialog resized or moved the invoking workspace tile.' }
    Switch-Workspace 7
    Wait-MoonCondition -Description 'floating application dialog leaves with its workspace' -Condition {
        ![MoonPromptFixture]::Presented($dialog) -and ![MoonPromptFixture]::Presented($browser)
    }
    Switch-Workspace 6
    Confirm-AppDialog $dialog '6' $naturalFrame
    Set-FixtureForeground $browser $browserProcess 'the browser on workspace 6'
    Prompt-Action $dialog $app 2
    Close-AppDialog $dialog
    $checks.Add('fresh unowned dialog keeps its native frame on workspace 6 while its application remembers workspace 1')

    # This regular window starts at the same size as the dialog, in the same process and class.
    $secondDocument = New-DocumentFixtureWindow 2
    Wait-MoonCondition -Description 'new resizable document follows saved workspace history' -Condition {
        $world = Query world
        $entry = $world.windows.PSObject.Properties[[string]$secondDocument]
        $entry -and !(Test-AppDialog $entry.Value) -and !$entry.Value.floating -and $world.workspaces[$entry.Value.workspace].name -eq '1'
    }
    if ($interactive) {
        Assert-FixtureForeground $browser 'the browser granting activation to the document application'
        Grant-MoonTestForeground $browserProcess.Id $app.Id
    }
    Switch-Workspace 1
    $docs = @($document,$secondDocument)
    $priorFrames = @{}
    Wait-DocumentLayout
    $world = Query world
    foreach ($id in $docs) {
        $entry = $world.windows.PSObject.Properties[[string]$id].Value
        if ($entry.floating -or (Test-AppDialog $entry) -or $world.workspaces[$entry.workspace].name -ne '1') { throw 'Expected two regular tiled documents on workspace 1.' }
    }
    $priorTree = $world.workspaces[0].tree | ConvertTo-Json -Depth 64 -Compress
    Set-FixtureForeground $document $app 'the invoking document on workspace 1'
    $reopened = New-DocumentFixtureWindow 1
    $naturalFrame = [MoonPromptFixture]::Frame($reopened)
    Prompt-Action $reopened $app 1
    Assert-FixtureForeground $reopened 'the reopened application dialog'
    Confirm-AppDialog $reopened '1' $naturalFrame
    $tree = (Query world).workspaces[0].tree | ConvertTo-Json -Depth 64 -Compress
    if ($tree -ne $priorTree) { throw 'The reopened app dialog changed the document tiling tree.' }
    Assert-DocumentFrames 'reopened'
    Prompt-Action $reopened $app 2
    Assert-FixtureForeground $document 'the document after application dialog dismissal'
    Close-AppDialog $reopened
    $checks.Add('a second ordinary document tiles while the reopened same-process dialog preserves both document frames and the tiling tree')
    Confirm-ApplicationConfirmation layered
    Confirm-ApplicationConfirmation owned
    $checks.Add('layered application and owner-modal confirmations preserve both document frames and restore input on dismissal')
    Confirm-ApplicationConfirmation quit
    $checks.Add('the ownerless topmost quit dialog preserves its opening frame and subsequent app resize while both documents remain tiled and enabled')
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
            if ($saved.'1password' -ne '1' -or $saved.credentialuibroker -ne '1' -or $saved.moondialogapp -ne '1') { throw 'Persisted prompt history changed.' }
        } elseif ($daemonId) { throw 'The prompt fixture daemon exited unexpectedly.' }
    } catch {
        $cleanupFailure = $_.Exception.Message
        if (!$failure) { throw }
        Write-Warning "Prompt fixture cleanup: $cleanupFailure"
    } finally {
        foreach ($child in $helpers) {
            if (!$child.HasExited) {
                $child.Kill()
                if (!$child.WaitForExit(5000)) { throw 'The owned fixture failed to exit during cleanup.' }
            }
            $child.Dispose()
        }
        foreach ($file in [IO.Directory]::EnumerateFiles($directory)) { [IO.File]::Delete($file) }
        [IO.Directory]::Delete($directory)
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($ReportPath)))
        $report = [ordered]@{
            checks=$checks.ToArray()
            layered_confirmations=@($confirmations | Where-Object variant -ne 'quit')
            quit_confirmation=($confirmations | Where-Object variant -eq 'quit')
            foreground_verified=$interactive; error=$failure; cleanup_error=$cleanupFailure
        }
        [IO.File]::WriteAllText($ReportPath,($report | ConvertTo-Json -Depth 8),$utf8)
        Write-Host ($report | ConvertTo-Json -Depth 8 -Compress)
    }
}
