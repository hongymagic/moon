[CmdletBinding()]
param([Parameter(Mandatory)][string]$BuildDirectory,[string]$ReportPath,[switch]$Measure,[switch]$AllowBackgroundDesktop)
. (Join-Path $PSScriptRoot 'install-common.ps1')
. (Join-Path $PSScriptRoot 'test-window-foreground.ps1')
$ErrorActionPreference='Stop'
if(!$ReportPath){$ReportPath=Join-Path $env:LOCALAPPDATA 'moon-dev\carousel-integration.json'}
[void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($ReportPath)))
$moon=Join-Path $BuildDirectory 'moon.exe'
$testwin=Join-Path $BuildDirectory 'testwin.exe'
if(@(Get-Process moon,testwin,glazewm,komorebi -ErrorAction SilentlyContinue).Count){throw 'Carousel integration needs the previous manager stopped and no active Moon/testwin instances.'}
$folder=Join-Path ([IO.Path]::GetTempPath()) ('moon-carousel-'+[guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($folder)
$config=Join-Path $folder 'config.toml'
[IO.File]::WriteAllText($config,"config-version=1`nworkspace-animation=true`n",[Text.UTF8Encoding]::new($false))
$journal=Join-Path $env:LOCALAPPDATA ('moon\journal-v1-session'+[Diagnostics.Process]::GetCurrentProcess().SessionId+'.json')
if(Test-Path $journal){throw 'A previous recovery journal needs restoration before this test.'}
Add-Type -TypeDefinition @'
using System;using System.Collections.Generic;using System.Runtime.InteropServices;using System.Text;
public static class MoonCarouselIntegration {
 [ComImport,Guid("A5CD92FF-29BE-454C-8D04-D82879FB3F1B"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
 interface IDesktopManager {
  [PreserveSig]int IsWindowOnCurrentVirtualDesktop(IntPtr window,[MarshalAs(UnmanagedType.Bool)]out bool current);
  [PreserveSig]int GetWindowDesktopId(IntPtr window,out Guid desktop);
 }
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr window);
 public static bool OnDesktop(long[] windows){
  var manager=(IDesktopManager)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("AA509086-5CA9-4C25-8F95-589D3C07B48A")));
  foreach(long id in windows){
   var window=new IntPtr(id);
   Guid desktop;bool current;
   if(!IsWindowVisible(window) || manager.GetWindowDesktopId(window,out desktop)!=0 || desktop==Guid.Empty ||
      manager.IsWindowOnCurrentVirtualDesktop(window,out current)!=0 || !current)return false;
  }
  return true;
 }
 [StructLayout(LayoutKind.Sequential)]public struct Rect{public int Left,Top,Right,Bottom;}
 delegate bool EnumProc(IntPtr h,IntPtr p);
 [DllImport("user32.dll")]static extern bool EnumWindows(EnumProc c,IntPtr p);
 [DllImport("user32.dll")]public static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr GetProp(IntPtr h,string key);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr RemoveProp(IntPtr h,string key);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
 [DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,uint a,out Rect r,uint n);
 [DllImport("dwmapi.dll",EntryPoint="DwmGetWindowAttribute")]static extern int GetCloak(IntPtr h,uint a,out uint r,uint n);
 [DllImport("user32.dll",SetLastError=true)]static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int width,int height,uint flags);
 public static long[] Windows(uint pid,string name){var v=new List<long>();EnumWindows((h,p)=>{uint id;GetWindowThreadProcessId(h,out id);var s=new StringBuilder(256);GetClassName(h,s,256);if(id==pid&&s.ToString()==name)v.Add(h.ToInt64());return true;},IntPtr.Zero);return v.ToArray();}
 public static Rect Frame(long h){Rect r;Marshal.ThrowExceptionForHR(DwmGetWindowAttribute(new IntPtr(h),9,out r,16));return r;}
 public static uint Cloak(long h){uint r;Marshal.ThrowExceptionForHR(GetCloak(new IntPtr(h),14,out r,4));return r;}

 public static Rect DisplaceHidden(long h,int targetX,int targetY){
  if(Cloak(h)==0)throw new InvalidOperationException("Expected a cloaked test window before moving it.");
  const uint keepSizeOrderActivation=0x0001|0x0004|0x0010|0x0200;
  if(!SetWindowPos(new IntPtr(h),IntPtr.Zero,targetX+64,targetY+48,0,0,keepSizeOrderActivation))
   throw new System.ComponentModel.Win32Exception();
  Rect stale=Frame(h);
  if(Math.Abs(stale.Left-targetX)<16 && Math.Abs(stale.Top-targetY)<16)
   throw new InvalidOperationException("The hidden test window did not move away from its target.");
  return stale;
 }

 public sealed class SwitchProbe : IDisposable {
  readonly long[] outgoing,incoming;
  readonly long displaced;
  readonly Rect stale;
  readonly System.Threading.Thread worker;
  readonly System.Threading.ManualResetEventSlim ready=new System.Threading.ManualResetEventSlim();
  volatile bool stop;
  Exception failure;
  int samples;
  public SwitchProbe(long[] outgoing,long[] incoming,Rect stale){
   if(outgoing.Length!=2 || incoming.Length!=2)throw new InvalidOperationException("Expected two occupied workspaces.");
   this.outgoing=outgoing;this.incoming=incoming;this.displaced=incoming[0];this.stale=stale;
   foreach(long h in outgoing)if(Cloak(h)!=0)throw new InvalidOperationException("Outgoing window started cloaked.");
   foreach(long h in incoming)if(Cloak(h)==0)throw new InvalidOperationException("Incoming window started visible.");
   worker=new System.Threading.Thread(Watch);worker.IsBackground=true;worker.Start();ready.Wait();
  }
  void Watch(){
   try{
    Sample();ready.Set();
    while(!stop){Sample();System.Threading.Thread.Yield();}
   }catch(Exception ex){failure=ex;ready.Set();}
  }
  bool Sample(){
   // Query outgoing first. A scan spanning a good one-way switch cannot
   // combine an early hidden destination with a later hidden source.
   int hidden=0,shown=0;
   foreach(long h in outgoing)if(Cloak(h)!=0)hidden++;
   foreach(long h in incoming){
    if(Cloak(h)!=0){
     if(hidden!=0)throw new InvalidOperationException("An outgoing window was already cloaked while incoming HWND "+h+" was still cloaked.");
    }else{
     shown++;
     if(h==displaced){
      Rect frame=Frame(h);
      if(frame.Left==stale.Left && frame.Top==stale.Top)
       throw new InvalidOperationException("Incoming HWND "+h+" was visible at its displaced position.");
     }
    }
   }
   samples++;
   return hidden==outgoing.Length && shown==incoming.Length;
  }
  public int Verify(){
   Dispose();
   if(failure!=null)throw new InvalidOperationException(failure.Message,failure);
   if(!Sample())throw new InvalidOperationException("Expected the switch to end on the destination workspace.");
   return samples;
  }
  public void Dispose(){if(stop)return;stop=true;worker.Join();ready.Dispose();}
 }
}
'@
[void][MoonCarouselIntegration]::SetThreadDpiAwarenessContext([IntPtr](-4))
function Moon([string[]]$Words) {
 $text=(Invoke-MoonNative $moon $Words).Output
 if($text.Trim().StartsWith('{') -or $text.Trim().StartsWith('[')) {
  $parsed=$text|ConvertFrom-Json
  foreach($item in $parsed){Write-Output $item}
 } else {$text}
}
function Wait-Workspace([int]$VisibleCount,[bool]$RequireForeground=$foregroundAvailable,[int]$Total=4) {
 Wait-MoonCondition -Description "$VisibleCount visible windows with exact native frames and no transition overlay" -Condition {
  $stats=Moon -Words @('query','stats');if($stats.carousel_active -or $stats.workspace_handoff.pending -or $stats.workspace_handoff.retry){return $false}
  $placements=@(Moon -Words @('query','windows'));$visible=@($placements|Where-Object visible)
  $script:lastObserved=[pscustomobject]@{stats=$stats;placements=$placements;foreground=[MoonCarouselIntegration]::GetForegroundWindow().ToInt64();native=@($placements|ForEach-Object{[pscustomobject]@{id=$_.id;frame=[MoonCarouselIntegration]::Frame([long]$_.id);cloak=[MoonCarouselIntegration]::Cloak([long]$_.id)}})}
  if($placements.Count -ne $Total -or $visible.Count -ne $VisibleCount){return $false}
  foreach($p in $placements){
   $cloak=[MoonCarouselIntegration]::Cloak([long]$p.id)
   if($p.visible){
    if($cloak -ne 0){return $false};$r=[MoonCarouselIntegration]::Frame([long]$p.id)
    if([Math]::Abs($r.Left-$p.rect.x)-gt 1 -or [Math]::Abs($r.Top-$p.rect.y)-gt 1 -or [Math]::Abs(($r.Right-$r.Left)-$p.rect.width)-gt 1 -or [Math]::Abs(($r.Bottom-$r.Top)-$p.rect.height)-gt 1){return $false}
   }elseif($cloak -eq 0){return $false}
  }
  if(!$RequireForeground){return $true}
  $world=Moon -Words @('query','world')
  return $world.focused -and [MoonCarouselIntegration]::GetForegroundWindow().ToInt64() -eq [long]$world.focused
 }
}
function Record([string]$Message){$checks.Add($Message);Write-Host "PASS $Message"}
function Test-WorkspaceHandoff([string]$Workspace) {
 $placements=@(Moon -Words @('query','windows'))
 $outgoing=[long[]]@($placements|Where-Object visible|ForEach-Object {$_.id})
 $incoming=@($placements|Where-Object {!$_.visible})
 if($incoming.Count -ne 2){throw 'Expected two incoming fixture windows.'}
 $tile=$incoming[0]
 $stale=[MoonCarouselIntegration]::DisplaceHidden([long]$tile.id,$tile.rect.x,$tile.rect.y)
 $probe=[MoonCarouselIntegration+SwitchProbe]::new($outgoing,[long[]]@($incoming|ForEach-Object {$_.id}),$stale)
 try {
  $null=Invoke-MoonRpc -Method command -DevelopmentPath $moon -Commands @("workspace $Workspace")
  # A command acknowledges the logical switch. Observe the native windows until
  # the handoff finishes, including work that follows that acknowledgement.
  Wait-Workspace 2
  $samples=$probe.Verify()
 }finally{$probe.Dispose()}
 return $samples
}
function Measure-WorkspaceSwitch([string]$Workspace) {
 $process=[Diagnostics.Process]::GetProcessById($owned)
 try {
  $process.Refresh();$before=[long]$process.WorkingSet64;$peak=$before
  $timer=[Diagnostics.Stopwatch]::StartNew()
  $null=Invoke-MoonRpc -Method command -DevelopmentPath $moon -Commands @("workspace $Workspace")
  $response=$timer.Elapsed.TotalMilliseconds
  $observed=$false;$bounds=@();$samples=0;$lastSample=$response;$maxGap=0.0
  do {
   # External HWND and process queries do not wake/redraw the daemon every sample.
   $overlays=@([MoonCarouselIntegration]::Windows([uint32]$owned,'moon.carousel'))
   $process.Refresh();$memory=[long]$process.WorkingSet64;$peak=[Math]::Max($peak,$memory)
   $now=$timer.Elapsed.TotalMilliseconds;$maxGap=[Math]::Max($maxGap,$now-$lastSample);$lastSample=$now;$samples++
   if(!$overlays.Count){break}
   if(!$observed){$bounds=@($overlays|ForEach-Object{[MoonCarouselIntegration]::Frame($_)})}
   $observed=$true
   if($timer.Elapsed.TotalSeconds -gt 2){throw 'The owned workspace overlay did not close within two seconds.'}
   Start-Sleep -Milliseconds 10
  }while($true)
  $ended=$timer.Elapsed.TotalMilliseconds
  if(!$observed){throw 'No workspace overlay was observed; an animation timing sample cannot be claimed.'}
  [pscustomobject]@{workspace=$Workspace;command_response_ms=$response;command_to_overlay_gone_ms=$ended;overlay_observed=$observed;overlay_bounds=$bounds;working_set_before=$before;working_set_peak_observed=$peak;working_set_after=$memory;external_samples=$samples;requested_poll_interval_ms=10;maximum_observation_gap_ms=$maxGap}
 }finally{$process.Dispose()}
}
function Stop-OwnedDaemon {
 # A restart may have replaced the recorded PID. The unique fixture path and
 # exact executable identify its successor; a different daemon is never stopped.
 try {$current=Moon -Words @('query','stats')}catch{return}
 if(![string]::Equals($current.executable,$moon,[StringComparison]::OrdinalIgnoreCase) -or ![string]::Equals($current.config_path,$config,[StringComparison]::OrdinalIgnoreCase)){throw 'A different daemon is running; it was left unchanged.'}
 $closing=[int]$current.process_id
 $null=Moon -Words @('exit')
 Wait-MoonCondition -Description 'owned workspace daemon exit' -Condition {!(Get-Process -Id $closing -ErrorAction SilentlyContinue)}
}
function Close-TestWindows($Process) {
 if(!$Process){return}
 try {
  if($Process.HasExited){return}
  foreach($h in [MoonCarouselIntegration]::Windows([uint32]$Process.Id,'MoonTestWindow')){
   [void][MoonCarouselIntegration]::PostMessage([IntPtr]$h,0x10,[IntPtr]::Zero,[IntPtr]::Zero)
  }
  if(!$Process.WaitForExit(5000)){throw 'Owned workspace test windows did not close.'}
 }finally{$Process.Dispose()}
}
function Hold-HandoffWindow([IntPtr]$Window,$Tile) {
 $null=[MoonCarouselIntegration]::DisplaceHidden($Window.ToInt64(),$Tile.rect.x,$Tile.rect.y)
 if(![MoonCarouselIntegration]::PostMessage($Window,0x8062,[IntPtr]::Zero,[IntPtr]::Zero)){throw 'Could not request the test window stall.'}
 Wait-MoonCondition -Description 'stalled window owns the gate' -Condition {[MoonCarouselIntegration]::GetProp($Window,'MoonTest.HandoffBusy') -ne [IntPtr]::Zero}
}
function Test-StalledHandoff([int]$Count) {
 $config=Join-Path $folder "load-$Count.toml"
 [IO.File]::WriteAllText($config,@'
config-version=1
workspace-animation=false
[[rules]]
commands=["move-to-workspace 1"]
matches=[{title={equals="moon test window 1"}}]
[[rules]]
commands=["set-floating","move-to-workspace 2"]
matches=[{title={regex="^moon test window ([2-9]|[1-9][0-9]+)$"}}]
[[rules]]
commands=["move-to-workspace 2"]
matches=[{title={equals="moon handoff fixture 1"}}]
'@,[Text.UTF8Encoding]::new($false))
 $owned=$null;$slow=$null;$fast=$null;$slowHwnd=[IntPtr]::Zero
 $trial=0
 $busy='MoonTest.HandoffBusy'
 try {
  $fixture=[Diagnostics.ProcessStartInfo]::new()
  $fixture.FileName=$testwin;$fixture.UseShellExecute=$false;$fixture.Arguments='1'
  $fixture.EnvironmentVariables['MOON_TESTWIN_HANDOFF_STALL']='1'
  $slow=[Diagnostics.Process]::Start($fixture)
  $fixture.EnvironmentVariables.Remove('MOON_TESTWIN_HANDOFF_STALL')
  $fixture.Arguments=[string]$Count
  $fast=[Diagnostics.Process]::Start($fixture)
  # EnumWindows can see new HWNDs before Explorer has a view for each one.
  # This test requires actual shell cloaks, including for the 32-window burst.
  Wait-MoonCondition -Description 'all owned handoff windows assigned to the current desktop' -Condition {
   $incoming=[MoonCarouselIntegration]::Windows($fast.Id,'MoonTestWindow')
   $stalled=[MoonCarouselIntegration]::Windows($slow.Id,'MoonTestWindow')
   $incoming.Length -eq $Count -and $stalled.Length -eq 1 -and
    [MoonCarouselIntegration]::OnDesktop($incoming+$stalled)
  }
  $slowHwnd=[IntPtr][MoonCarouselIntegration]::Windows($slow.Id,'MoonTestWindow')[0]
  $owned=(Moon -Words @('start','--background','--only','testwin','--hook','--config',$config)).process_id
  $null=Invoke-MoonRpc command -DevelopmentPath $moon -Commands 'workspace 1'
  Wait-Workspace 1 $false ($Count+1)
  $source=[long]@($script:lastObserved.placements|Where-Object visible)[0].id
  $tile=@($script:lastObserved.placements|Where-Object id -eq $slowHwnd.ToInt64())[0]
  if(!$tile -or $tile.floating -or $tile.visible -or $source -notin [MoonCarouselIntegration]::Windows($fast.Id,'MoonTestWindow')){throw 'Wrong source or destination in stalled handoff fixture.'}
  $keyboard=Try-Set-MoonTestForeground $source $fast.Id
  if($keyboard){Grant-MoonTestForeground $fast.Id $owned}
  elseif(!$AllowBackgroundDesktop){throw 'Unable to test a real workspace shortcut on the owned window.'}
  $samples=[Collections.Generic.List[double]]::new()
  $rounds=if($keyboard){20}else{3}
  foreach($trial in 1..$rounds){
   Hold-HandoffWindow $slowHwnd $tile
   try {
    $null=Invoke-MoonRpc command -DevelopmentPath $moon -Commands 'workspace 2'
    $stats=Invoke-MoonRpc query stats -DevelopmentPath $moon
    $unsettled=$stats.workspace_handoff.pending -or $stats.workspace_handoff.retry
    if(!$unsettled -or [MoonCarouselIntegration]::Cloak($source) -ne 0 -or [MoonCarouselIntegration]::Cloak($slowHwnd.ToInt64()) -eq 0){throw 'Expected the old workspace to remain visible while its destination was stalled.'}
    $timer=[Diagnostics.Stopwatch]::StartNew()
    if($keyboard){
     [MoonElevatedNative]::Chord($source,0x31)
     # IPC is an ordering boundary. Give the shortcut its own dispatch deadline
     # before the observer asks for state. The daemon timestamps the sample.
     Start-Sleep -Milliseconds 32
    }
    else{$null=Invoke-MoonRpc command -DevelopmentPath $moon -Commands 'workspace 1'}
    Wait-MoonCondition -Seconds 4 -Description 'reversal dispatched while the destination GUI thread is stalled' -Condition {
     $world=Invoke-MoonRpc query world -DevelopmentPath $moon
     $index=$world.active.PSObject.Properties[[string]$world.active_monitor].Value
     $world.workspaces[$index].name -eq '1'
    }
    if([MoonCarouselIntegration]::GetProp($slowHwnd,$busy) -eq [IntPtr]::Zero){throw 'The GUI stall expired before the daemon processed the reversal.'}
    if($keyboard){
     $after=Invoke-MoonRpc query stats -DevelopmentPath $moon
     if(@($after.key_to_dispatch_us).Count -ne @($stats.key_to_dispatch_us).Count+1){throw 'Expected one dispatch sample for the owned Alt+1 chord.'}
     $samples.Add($after.key_to_dispatch_us[-1]/1000.0)
    }else{$samples.Add($timer.Elapsed.TotalMilliseconds)}
   }finally{[void][MoonCarouselIntegration]::RemoveProp($slowHwnd,$busy)}
   Wait-Workspace 1 $keyboard ($Count+1)
   if([MoonCarouselIntegration]::Cloak($source) -ne 0 -or [MoonCarouselIntegration]::Cloak($slowHwnd.ToInt64()) -eq 0){throw 'An obsolete handoff overrode the reversal.'}
  }
  if($Count -eq 1){Hold-HandoffWindow $slowHwnd $tile}
  try{
   $null=Invoke-MoonRpc command -DevelopmentPath $moon -Commands 'workspace 2'
   if($Count -eq 1){
    Wait-MoonCondition -Seconds 4 -Description 'retry scheduled for the stalled destination' -Condition {
     [bool](Invoke-MoonRpc query stats -DevelopmentPath $moon).workspace_handoff.error
    }
    if([MoonCarouselIntegration]::GetProp($slowHwnd,$busy) -eq [IntPtr]::Zero -or [MoonCarouselIntegration]::Cloak($source) -ne 0 -or [MoonCarouselIntegration]::Cloak($slowHwnd.ToInt64()) -eq 0){throw 'A timed-out placement exposed an unfinished destination.'}
   }
  }finally{[void][MoonCarouselIntegration]::RemoveProp($slowHwnd,$busy)}
  Wait-Workspace $Count $false ($Count+1)
  $destination=@($script:lastObserved.placements|Where-Object visible|ForEach-Object {$_.id})
  if($slowHwnd.ToInt64() -notin $destination -or $source -in $destination){throw 'Releasing the stalled window did not finish the requested handoff.'}
  $sorted=@($samples|Sort-Object)
  [pscustomobject]@{incoming_windows=$Count;trials=$rounds;clock=$(if($keyboard){'hook to dispatch'}else{'IPC reversal through logical state observation'});p95_ms=$sorted[[int][Math]::Ceiling(0.95*$rounds)-1];samples_ms=$samples.ToArray()}
 }catch{
  throw "Stalled handoff with $Count incoming windows, trial $trial. $($_.Exception.Message)"
 }finally{
  if($slowHwnd -ne [IntPtr]::Zero){[void][MoonCarouselIntegration]::RemoveProp($slowHwnd,$busy)}
  try {if($owned){Stop-OwnedDaemon}}finally{try{Close-TestWindows $fast}finally{Close-TestWindows $slow}}
 }
}
$helper=$null;$owned=$null;$original=@{};$checks=[Collections.Generic.List[string]]::new();$script:lastObserved=$null
$measurements=[Collections.Generic.List[object]]::new();$measurementMonitors=$null
try {
 $start=[Diagnostics.ProcessStartInfo]::new();$start.FileName=$testwin;$start.Arguments='4';$start.UseShellExecute=$false
 $helper=[Diagnostics.Process]::Start($start)
 Wait-MoonCondition -Description 'four owned windows' -Condition {@([MoonCarouselIntegration]::Windows([uint32]$helper.Id,'MoonTestWindow')).Count -eq 4}
 foreach($h in [MoonCarouselIntegration]::Windows([uint32]$helper.Id,'MoonTestWindow')){$original[[string]$h]=[MoonCarouselIntegration]::Frame($h)}
 $startArguments=@('start','--background','--only','testwin','--no-hook','--config',$config)
 if($Measure){$startArguments+='--surfaces'}
 $ready=Moon -Words $startArguments;$owned=[int]$ready.process_id
 Wait-Workspace 4 $false
 $foregroundAvailable=Try-Set-MoonTestForeground (Moon -Words @('query','world')).focused $helper.Id
 if($foregroundAvailable){Grant-MoonTestForeground $helper.Id $owned}
 else {
  if(!$AllowBackgroundDesktop -or $Measure){throw 'Windows refused to activate the owned carousel test window.'}
  Write-Host 'SKIP native foreground and external activation. This runner did not grant foreground activation to its own test window.'
 }
 Record 'Workspace motion preserves the ordinary four-window tiled layout'
 $null=Moon -Words @('move-to-workspace','2')
 $null=Moon -Words @('move-to-workspace','2')
 Wait-Workspace 2
 Record 'Two populated workspaces retain two native tiles each'
 $activeObserved=$false
 if($Measure){$measurementMonitors=(Invoke-MoonRpc -Method query -Query world -DevelopmentPath $moon).monitors}
 $switches=if($Measure){@('2','1','2','1','2','1')}else{@('2','1','2','1')}
 foreach($workspace in $switches){
  if($Measure){$sample=Measure-WorkspaceSwitch $workspace;$measurements.Add($sample);$activeObserved=$activeObserved -or $sample.overlay_observed}
  else{$null=Moon -Words @('workspace',$workspace);$activeObserved=$activeObserved -or [bool](Moon -Words @('query','stats')).carousel_active}
  Wait-Workspace 2
 }
 Record 'Whole-workspace switches settle to exact native frames and cloak state'
 $animatedHandoffSamples=Test-WorkspaceHandoff '2'
 $workspaceTwoWindows=@($script:lastObserved.placements|Where-Object visible|ForEach-Object {$_.id})
 Record 'Animated switches reveal positioned destination tiles before cloaking outgoing tiles'
 if($foregroundAvailable){
  $hidden=@(Moon -Words @('query','windows')|Where-Object {!$_.visible})[0]
  Grant-MoonTestForeground $helper.Id $PID
  if(![MoonCarouselIntegration]::SetForegroundWindow([IntPtr][long]$hidden.id)){throw 'Windows refused foreground for the owned hidden-workspace fixture.'}
  Wait-MoonCondition -Description 'external window focus activates its containing workspace' -Condition {(Moon -Words @('query','world')).focused -eq [long]$hidden.id}
  Wait-Workspace 2
  Grant-MoonTestForeground $helper.Id $owned
  Record 'Focusing an owned window activates the workspace containing it'
 }
 $activeBefore=(Moon -Words @('query','world')).active|ConvertTo-Json -Compress
 $null=Moon -Words @('focus','left');$null=Moon -Words @('focus','right')
 if((Moon -Words @('query','stats')).carousel_active -or ((Moon -Words @('query','world')).active|ConvertTo-Json -Compress) -ne $activeBefore){throw 'Focus inside a workspace incorrectly started a workspace transition.'}
 Wait-Workspace 2
 Record 'Focus within one workspace preserves the canvas and has no slide'
 $null=Invoke-MoonRpc -Method command -DevelopmentPath $moon -Commands @('workspace 1','workspace 2','workspace 1','workspace 2','workspace 1','workspace 2')
 Wait-Workspace 2
 $visibleWindows=@($script:lastObserved.placements|Where-Object visible|ForEach-Object {$_.id})
 if(Compare-Object $workspaceTwoWindows $visibleWindows){throw 'Rapid reversals finished on the wrong workspace.'}
 Record 'Rapid workspace changes settle without stale overlays or lost windows'
 $null=Moon -Words @('workspace','3');Wait-Workspace 0 $false
 $null=Moon -Words @('workspace','1');Wait-Workspace 2
 Record 'Switching to and from an empty workspace restores all native visibility'
 [IO.File]::WriteAllText($config,"config-version=1`nworkspace-animation=false`n",[Text.UTF8Encoding]::new($false))
 $null=Moon -Words @('reload')
 $instantHandoffSamples=Test-WorkspaceHandoff '2'
 if((Moon -Words @('query','stats')).carousel_active){throw 'Disabled workspace animation still presented an overlay.'}
 Record 'Instant switches reveal positioned destination tiles before cloaking outgoing tiles'
 $before=Get-MoonLayoutFingerprint -World (Moon -Words @('query','world')) -Placements @(Moon -Words @('query','windows'))
 $null=Moon -Words @('restart')
 Wait-MoonCondition -Description 'workspace daemon restarts' -Condition {$s=Moon -Words @('query','stats');$s.process_id -ne $owned}
 $owned=[int](Moon -Words @('query','stats')).process_id
 Wait-Workspace 2
 $after=Get-MoonLayoutFingerprint -World (Moon -Words @('query','world')) -Placements @(Moon -Words @('query','windows'))
 if($after -ne $before){throw 'Restart changed workspace membership, ordering, focus or geometry.'}
 Record 'Restart preserves workspace trees, membership, focus and native geometry'
 Stop-OwnedDaemon
 Wait-MoonCondition -Description 'recovery journal closes normally' -Condition {!(Test-Path $journal)}
 foreach($h in [MoonCarouselIntegration]::Windows([uint32]$helper.Id,'MoonTestWindow')){
  if([MoonCarouselIntegration]::Cloak($h) -ne 0){throw 'Exit left an owned window cloaked.'}
  $frame=[MoonCarouselIntegration]::Frame($h)
  foreach($edge in @('Left','Top','Right','Bottom')){if([Math]::Abs($frame.$edge-$original[[string]$h].$edge)-gt 1){throw 'Exit did not restore original owned window frames.'}}
 }
 Record 'Exit restores all original frames and visibility'
 Close-TestWindows $helper
 $helper=$null;$owned=$null
 if(!('MoonElevatedNative' -as [type])){& (Join-Path $PSScriptRoot 'verify-elevated.ps1') -CompileOnly | Out-Null}
 $load=@(foreach($count in 1,8,32){Test-StalledHandoff $count})
 Record 'Subsequent workspace commands dispatch with a stalled window at 1, 8 and 32 incoming windows'
 $report=[pscustomobject]@{passed=$true;checks=$checks.ToArray();foreground_checked=$foregroundAvailable;animation_active_observed=$activeObserved;handoff_samples=@{animated=$animatedHandoffSamples;instant=$instantHandoffSamples;stalled=$load};moon_sha256=(Get-FileHash $moon -Algorithm SHA256).Hash;config=$config;measurement=[pscustomobject]@{enabled=[bool]$Measure;bar_and_borders=[bool]$Measure;monitors=$measurementMonitors;switches=$measurements.ToArray();clock_scope='Direct IPC request through disappearance of the owned overlay HWND; not hook-to-placement or compositor presentation latency'}}
 [IO.File]::WriteAllText($ReportPath,($report|ConvertTo-Json -Depth 12),[Text.UTF8Encoding]::new($false));$report|ConvertTo-Json -Depth 12
}catch{
 if($script:lastObserved){
  if($env:GITHUB_ACTIONS -eq 'true' -and $script:lastObserved.foreground){
   [uint32]$owner=0
   if([MoonCarouselIntegration]::GetWindowThreadProcessId([IntPtr]$script:lastObserved.foreground,[ref]$owner)){
    $process=Get-Process -Id $owner -ErrorAction SilentlyContinue
    if($process){Write-Host "Last observed foreground process was $($process.ProcessName)."}
   }
  }
  [IO.File]::WriteAllText(($ReportPath+'.failure.json'),($script:lastObserved|ConvertTo-Json -Depth 30),[Text.UTF8Encoding]::new($false))
 }
 throw
}finally{
 try {if($owned){Stop-OwnedDaemon}}
 finally {Close-TestWindows $helper}
}
