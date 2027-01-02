# Dot-sourced by integration.ps1. No input or window changes outside a disposable hosted runner.
function Initialize-WorkspaceDrag {
    if (!('MoonWorkspaceDrag' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MoonWorkspaceDrag {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Mouse { public int x,y; public uint data,flags,time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct Keyboard { public ushort key,scan; public uint flags,time; public UIntPtr extra; }
    [StructLayout(LayoutKind.Explicit)] struct Data {
        [FieldOffset(0)] public Mouse mouse;
        [FieldOffset(0)] public Keyboard keyboard;
    }
    [StructLayout(LayoutKind.Sequential)] struct Input { public uint type; public Data data; }
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
    static Input Key(ushort key,bool up) {
        var input=new Input { type=1 };
        input.data.keyboard.key=key;
        input.data.keyboard.flags=up?2u:0u;
        return input;
    }
    public static void SwitchTab(long expected,uint owner) {
        uint pid;
        var current=GetForegroundWindow();
        if(current.ToInt64()!=expected || GetWindowThreadProcessId(current,out pid)==0 || pid!=owner)
            throw new Exception("The tab fixture lost its owned foreground.");
        foreach(var key in new[]{9,16,17,18,91,92}) {
            if(GetAsyncKeyState(key)<0) throw new Exception("A modifier or Tab is already pressed.");
        }
        var keys=new[]{Key(18,false),Key(9,false),Key(9,true),Key(18,true)};
        if(SendInput(4,keys,Marshal.SizeOf(typeof(Input)))!=4) throw new Exception("Windows refused the tab switch.");
    }
    [StructLayout(LayoutKind.Sequential)] struct Gui {
        public int size,flags;
        public IntPtr active,focus,capture,menu,move,caret;
        public int left,top,right,bottom;
    }
    [DllImport("user32.dll")] static extern uint SendInput(uint count,Input[] inputs,int size);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h,uint msg,IntPtr wp,IntPtr lp,uint flags,uint ms,out UIntPtr result);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,IntPtr unused);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread,ref Gui info);
    [DllImport("user32.dll")] static extern int GetWindowRgn(IntPtr window,IntPtr region);
    [DllImport("gdi32.dll")] static extern IntPtr CreateRectRgn(int l,int t,int r,int b);
    [DllImport("gdi32.dll")] static extern bool PtInRegion(IntPtr region,int x,int y);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr obj);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string name,string title);
    [DllImport("user32.dll")] static extern bool SystemParametersInfoW(uint action,uint arg,out int value,uint flags);
    [DllImport("user32.dll")] static extern bool SystemParametersInfoW(uint action,uint arg,IntPtr unused,uint flags);
    public static bool FullDrag {
        get { int on; if(!SystemParametersInfoW(0x26,0,out on,0)) throw new Exception("Cannot read window dragging preference."); return on!=0; }
        set { if(!SystemParametersInfoW(0x25,value?1u:0u,IntPtr.Zero,0)) throw new Exception("Cannot set window dragging preference."); }
    }
    public static Point Cursor() {
        Point p;
        if(!GetCursorPos(out p)) throw new Exception("Input desktop unavailable.");
        return p;
    }
    public static void Move(int x,int y) {
        if(!SetCursorPos(x,y)) throw new Exception("Cannot move the fixture pointer.");
    }
    public static void Button(bool down) {
        var input=new Input();
        input.data.mouse.flags=down?2u:4u;
        if(SendInput(1,new[]{input},Marshal.SizeOf(typeof(Input)))!=1) throw new Exception("Mouse input refused.");
    }
    public static bool OnCaption(long source) {
        Point p=Cursor();
        var hwnd=new IntPtr(source);
        UIntPtr hit;
        return GetAsyncKeyState(1)>=0 && GetAsyncKeyState(2)>=0 && GetSystemMetrics(23)==0 &&
            WindowFromPoint(p)==hwnd &&
            SendMessageTimeoutW(hwnd,0x84,IntPtr.Zero,new IntPtr((p.Y<<16)|(p.X&65535)),3,1000,out hit)!=IntPtr.Zero &&
            hit.ToUInt64()==2; // HTCAPTION
    }
    public static bool Moving(long source) {
        var hwnd=new IntPtr(source);
        uint thread=GetWindowThreadProcessId(hwnd,IntPtr.Zero);
        var info=new Gui {size=Marshal.SizeOf(typeof(Gui))};
        return thread!=0 && GetGUIThreadInfo(thread,ref info) && (info.flags&2)!=0 && info.move==hwnd;
    }
    public static bool OutlineWidth(IntPtr window,int height,int dpi) {
        var region=CreateRectRgn(0,0,0,0);
        if(region==IntPtr.Zero) throw new Exception("Cannot allocate the region probe.");
        try {
            int width=(4*dpi+48)/96; // The native outline is four logical pixels.
            return GetWindowRgn(window,region)!=0 && PtInRegion(region,width-1,height/2) &&
                !PtInRegion(region,width,height/2);
        } finally { DeleteObject(region); }
    }
}
'@
    }
}

function Test-WorkspaceDrag([long]$Source, [long]$Target) {
    $check = 'desktop title-bar drag, native outline, center swap and Undo'
    if ((!$WorkspaceToolsOnly -and !$MixedDpiOnly) -or $env:GITHUB_ACTIONS -ne 'true' -or
        $env:MOON_TEST_RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
        $reason = 'Pointer input is restricted to the GitHub-hosted Windows workspace fixture.'
        $results.Add([pscustomobject]@{name=$check;skipped=$true;reason=$reason})
        Write-Host "SKIP $check. $reason"
        return
    }
    Wait-WorkspaceLayout
    $tiles = @(Invoke-Moon query windows | Sort-Object { $_.rect.x })
    if ($tiles.Count -ne 4 -or $daemon.HasExited -or $daemon.Id -ne $ownedDaemon) {
        throw 'The pointer fixture requires four owned tiles and its own running daemon.'
    }
    foreach ($tile in $tiles) {
        Assert-HelperIdentity $tile.id
        if (!$tile.visible -or $tile.floating -or $tile.fullscreen) { throw 'Expected ordinary visible tiles.' }
    }
    if (!$MixedDpiOnly) {
        $source = [long]$tiles[1].id
        $target = [long]$tiles[2].id
    }
    if ($source -eq $target -or $tiles.id -notcontains $source -or $tiles.id -notcontains $target) {
        throw 'Expected two distinct owned drag endpoints.'
    }
    # Pass 1 to testwin's activation message to disable its fallback click.
    # A refusal must end this check before any pointer movement or button input.
    $granted = [MoonTestForeground]::Request($source, $helper.Id, 0x8060, 1)
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    while ($granted -and [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $source -and
        [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 50 }
    if (!$granted -or [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $source) {
        $reason = 'Windows did not grant foreground activation to the owned drag source.'
        if (!$AllowBackgroundDesktop) { throw $reason }
        $results.Add([pscustomobject]@{name=$check;skipped=$true;reason=$reason})
        Write-Host "SKIP $check. $reason"
        return
    }
    Wait-Until -Description 'owned drag source receives logical focus' -Condition {
        [MoonIntegrationNative]::GetForegroundWindow().ToInt64() -eq $source -and
            (Invoke-Moon query world).focused -eq $source
    }
    Initialize-WorkspaceDrag
    $original = @{}
    foreach ($tile in $tiles) { $original[[long]$tile.id] = [MoonIntegrationNative]::Frame([long]$tile.id) }
    $before = @($tiles | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $from = $original[$source]
    $to = $original[$target]
    $centerX = [int](($to.Left+$to.Right)/2)
    $centerY = [int](($to.Top+$to.Bottom)/2)
    $sourceDpi = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$source)
    $targetDpi = [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$target)
    if ($MixedDpiOnly -and (!$sourceDpi -or !$targetDpi -or $sourceDpi -eq $targetDpi)) {
        throw 'Drag endpoints must have different native DPI.'
    }
    $dpi = $sourceDpi / 96.0
    $x = $from.Left + [int][Math]::Min(56 * $dpi, ($from.Right - $from.Left) / 4)
    $y = $from.Top + [int](15 * $dpi)
    $saved = [MoonWorkspaceDrag]::Cursor()
    $full = [MoonWorkspaceDrag]::FullDrag
    try {
        if (!$full) { [MoonWorkspaceDrag]::FullDrag = $true }
        [MoonWorkspaceDrag]::Move($x, $y)
        Start-Sleep -Milliseconds 80
        Assert-HelperIdentity $source
        if ([MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $source -or
            ![MoonWorkspaceDrag]::OnCaption($source)) { throw 'Refused input outside the owned foreground caption.' }
        [MoonWorkspaceDrag]::Button($true)
        try {
            Start-Sleep -Milliseconds 80
            # First cross the system drag threshold, then wait until the move loop is observable.
            [MoonWorkspaceDrag]::Move(($x + 10), ($y + 10))
            Wait-Until -Seconds 4 -Description 'testwin enters its native move loop' -Condition {
                [MoonWorkspaceDrag]::Moving($source)
            }
            Start-Sleep -Milliseconds 200
            Assert-HelperIdentity $target
            if ([MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $source -or
                ![MoonWorkspaceDrag]::Moving($source)) { throw 'The owned source lost its native move loop.' }
            [MoonWorkspaceDrag]::Move(($centerX - 8), $centerY)
            Start-Sleep -Milliseconds 80
            [MoonWorkspaceDrag]::Move($centerX, $centerY)
            if ($MixedDpiOnly) {
                Wait-Until -Seconds 5 -Description 'the moving HWND adopts the destination DPI' -Condition {
                    [MoonIntegrationNative]::GetDpiForWindow([IntPtr]$source) -eq $targetDpi
                }
            }
            Wait-Until -Seconds 5 -Description 'the destination fill and both outlines match the planned swap before release' -Condition {
                $fill = [MoonWorkspaceDrag]::FindWindow('moon.drop-fill', $null)
                $back = [MoonWorkspaceDrag]::FindWindow('moon.drop-return', $null)
                foreach ($marker in @($fill,$back)) {
                    if ($marker -eq [IntPtr]::Zero -or [MoonIntegrationNative]::Owner($marker.ToInt64()) -ne $ownedDaemon -or
                        ![MoonIntegrationNative]::IsWindowVisible($marker)) { return $false }
                }
                if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($fill.ToInt64())) $to) -or
                    !(Test-EffectFrame ([MoonIntegrationNative]::Frame($back.ToInt64())) $from)) { return $false }
                $outline = [MoonWorkspaceDrag]::FindWindow('moon.drop-preview', $null)
                $outline -ne [IntPtr]::Zero -and [MoonIntegrationNative]::Owner($outline.ToInt64()) -eq $ownedDaemon -and
                    [MoonIntegrationNative]::IsWindowVisible($outline) -and
                    (!$MixedDpiOnly -or ([MoonIntegrationNative]::GetDpiForWindow($outline) -eq $targetDpi -and
                        [MoonWorkspaceDrag]::OutlineWidth($outline, ($to.Bottom-$to.Top), $targetDpi))) -and
                    (Test-EffectFrame ([MoonIntegrationNative]::Frame($outline.ToInt64())) $to)
            }
            if ([MoonIntegrationNative]::GetForegroundWindow().ToInt64() -ne $source -or
                (@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
                throw 'The preview stole focus or committed a layout before release.'
            }
        } finally { [MoonWorkspaceDrag]::Button($false) }
        Wait-Until -Description 'release commits the swap and removes the outline' -Condition {
            [MoonWorkspaceDrag]::FindWindow('moon.drop-preview', $null) -eq [IntPtr]::Zero -and
                [MoonWorkspaceDrag]::FindWindow('moon.drop-fill', $null) -eq [IntPtr]::Zero -and
                [MoonWorkspaceDrag]::FindWindow('moon.drop-return', $null) -eq [IntPtr]::Zero -and
                (Test-EffectFrame ([MoonIntegrationNative]::Frame($source)) $to) -and
                (Test-EffectFrame ([MoonIntegrationNative]::Frame($target)) $from) -and
                (Invoke-Moon query undo).label -eq 'Swap tiles'
        }
        Wait-WorkspaceLayout
        if ($MixedDpiOnly) { Assert-SwappedDpi $source $target $targetDpi $sourceDpi }
        foreach ($other in $original.Keys) {
            if ($other -eq $source -or $other -eq $target) { continue }
            if (!(Test-EffectFrame ([MoonIntegrationNative]::Frame($other)) $original[$other])) {
                throw 'An uninvolved tile moved during the swap.'
            }
        }
        $null = Invoke-Moon undo
        Wait-WorkspaceLayout
        if ($MixedDpiOnly) { Assert-SwappedDpi $source $target $sourceDpi $targetDpi }
        if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
            throw 'Undo did not restore the original drag layout.'
        }
        if ($MixedDpiOnly) { $check = "$check ($sourceDpi to $targetDpi DPI)" }
        Record-Pass $check
    } catch {
        if ($MixedDpiOnly) {
            foreach ($id in $source,$target) {
                Assert-HelperIdentity $id
                $native = [MoonIntegrationNative]::Frame($id)
                $outer = [MoonIntegrationNative]::Outer($id)
                $data = @{ before=$original[$id]; after=$native; outer=$outer; dpi=[MoonIntegrationNative]::GetDpiForWindow([IntPtr]$id) }
                Write-Host ($data | ConvertTo-Json -Compress)
            }
        }
        throw
    } finally {
        try { [MoonWorkspaceDrag]::Move($saved.X, $saved.Y) }
        finally { if (!$full) { [MoonWorkspaceDrag]::FullDrag = $false } }
    }
}
