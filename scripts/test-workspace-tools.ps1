# Dot-sourced only by the disposable four-window integration fixture. Keep all
# state changes behind the public daemon API, with native frame assertions.
function Wait-WorkspaceLayout {
    Assert-Placements
    Wait-Until -Description 'workspace handoff settles' -Condition {
        $handoff = (Invoke-Moon query stats).workspace_handoff
        !$handoff.pending -and !$handoff.retry
    }
}

function Get-WorkspaceTarget($Catalog, [long]$Window) {
    Assert-HelperIdentity $Window
    $matchesById = @($Catalog.windows | Where-Object { [long]$_.id -eq $Window })
    if ($matchesById.Count -ne 1) { throw 'Expected one entry for the helper in the desktop catalog.' }
    $item = $matchesById[0]
    return @{id=$item.id;process_id=$item.process_id;process_birth=$item.process_birth}
}

function Test-WorkspaceDrop([long]$Source,[long]$Destination,[string]$Zone) {
    $before = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $catalog = Invoke-Moon query desktop
    $request = @{
        version=1; id='drop'; method='tile-drop'; generation=$catalog.generation; revision=$catalog.revision
        source=(Get-WorkspaceTarget $catalog $Source)
        target=(Get-WorkspaceTarget $catalog $Destination)
        zone=$Zone; preview=$true
    }
    $predicted = Invoke-PublicRequest $request
    if (!$predicted.ok -or $predicted.revision -ne [long]$catalog.revision) { throw "Invalid $Zone drop preview. $($predicted.error)" }
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw 'Preview changed the committed layout.'
    }
    Assert-Placements
    $request.preview = $false
    $committed = Invoke-PublicRequest $request
    if (!$committed.ok) { throw "Could not apply the previewed drop. $($committed.error)" }
    Wait-WorkspaceLayout
    $landed = @(Invoke-Moon query windows | Where-Object { $_.id -eq $Source })
    foreach ($field in @('x','y','width','height')) {
        if ($landed.Count -ne 1 -or $landed[0].rect.$field -ne $predicted.result.rect.$field) {
            throw "The live $Zone placement differs from the preview."
        }
    }
    if ((Invoke-PublicRequest $request).ok) { throw 'A drop using the stale revision was accepted twice.' }
    $null = Invoke-Moon undo
    Wait-WorkspaceLayout
    if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $before) {
        throw "Undo did not restore all four slots after the $Zone drop."
    }
}

function Test-TileMinimum([long]$First, [long]$Second) {
    Assert-HelperIdentity $First
    Assert-HelperIdentity $Second
    $before = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $pair = @(Invoke-Moon query windows | Where-Object visible)
    $a = $pair | Where-Object { $_.id -eq $First }
    $b = $pair | Where-Object { $_.id -eq $Second }
    if ($pair.Count -ne 2 -or !$a -or !$b -or $b.rect.width -lt 220) { throw 'Expected two ordinary tiles for the size fixture.' }
    $outer = [MoonIntegrationNative]::Outer($First)
    $gain = 48
    $width = $outer.Right - $outer.Left + $gain
    $key = 'MoonTest.MinimumWidth'
    if (![MoonIntegrationNative]::SetPropW([IntPtr]$First,$key,[IntPtr]$width)) { throw 'Cannot set the test minimum.' }
    try {
        if (![MoonIntegrationNative]::SetWindowPos([IntPtr]$First,[IntPtr]::Zero,0,0,$width,($outer.Bottom-$outer.Top),0x16)) {
            throw 'Could not request the larger helper frame.'
        }
        Wait-Until -Description 'one refusal series and a temporary split' -Condition {
            $tiles = @(Invoke-Moon query windows | Where-Object visible)
            $wide = $tiles | Where-Object { $_.id -eq $First }
            $narrow = $tiles | Where-Object { $_.id -eq $Second }
            $wide -and $narrow -and !$wide.floating -and !$narrow.floating -and
                $wide.rect.width -eq ($a.rect.width + $gain) -and $narrow.rect.width -eq ($b.rect.width - $gain)
        }
        Wait-WorkspaceLayout
    } finally {
        Assert-HelperIdentity $First
        [void][MoonIntegrationNative]::RemovePropW([IntPtr]$First,$key)
    }
    # Do not move either window. Moon must detect the relaxed minimum.
    Wait-Until -Description 'original proportions after removing the minimum' -Condition {
        (@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -eq $before
    }
    Wait-WorkspaceLayout
    Record-Pass 'size refusal changes only two native widths and releasing the minimum restores the original frames'
}

function Test-WorkspaceTools {
    Wait-WorkspaceLayout
    $tiles = @(Invoke-Moon query windows | Sort-Object { $_.rect.x })
    if ($tiles.Count -ne 4) { throw 'Expected exactly four owned workspace tiles.' }
    foreach ($tile in $tiles) { Assert-HelperIdentity $tile.id }
    $a = [long]$tiles[0].id
    $b = [long]$tiles[1].id
    $c = [long]$tiles[2].id
    $d = [long]$tiles[3].id

    $null = Invoke-Moon window $b focus
    Wait-Until -Description 'logical focus on second tile' -Condition { (Invoke-Moon query world).focused -eq $b }
    $null = Invoke-Moon focus next
    Wait-Until -Description 'next tile in layout order' -Condition { (Invoke-Moon query world).focused -eq $c }
    $null = Invoke-Moon focus previous
    Wait-Until -Description 'previous tile in layout order' -Condition { (Invoke-Moon query world).focused -eq $b }
    $original = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $null = Invoke-Moon resize width '+5%'
    Wait-WorkspaceLayout
    $unequal = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($unequal.Maximum - $unequal.Minimum -le 2) { throw 'Fixture resize did not change the split.' }
    $resized = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    $null = Invoke-Moon balance
    Wait-WorkspaceLayout
    $sizes = Invoke-Moon query windows | ForEach-Object { $_.rect.width } | Measure-Object -Maximum -Minimum
    if ($sizes.Maximum - $sizes.Minimum -gt 2) { throw 'Balance left unequal tiles.' }
    Record-Pass 'workspace-local cycling and balance match the native layout'

    $balanced = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    foreach ($edit in @(
        @{command='undo'; expected=$resized}
        @{command='undo'; expected=$original}
        @{command='redo'; expected=$resized}
        @{command='redo'; expected=$balanced}
    )) {
        $null = Invoke-Moon $edit.command
        Wait-WorkspaceLayout
        $current = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
        if ($current -ne $edit.expected) { throw "Layout history failed to restore all four positions after $($edit.command)." }
    }
    if ((Invoke-Moon query undo).redo_label) { throw 'Redo stayed available past the newest edit.' }
    Record-Pass 'two Undo and two Redo operations restore the four native frames in order'

    $report = Invoke-Moon query report
    if ($report.windows.Count -ne 4 -or $report.mismatches -ne 0 -or $report.unavailable -ne 0 -or $report.switch_pending) {
        throw 'Diagnostic report did not confirm the four settled windows.'
    }
    if (($report | ConvertTo-Json -Depth 16) -match 'MoonTestWindow|moon test window|testwin|config with spaces') { throw 'Report leaked helper metadata.' }
    $live = Invoke-Moon explain
    # The first admission seeds app history even within one discovery pass.
    $sources = @($live.windows | Where-Object { $_.app -ieq 'testwin' -and $_.placement.initial_workspace -eq 1 } |
        ForEach-Object { $_.placement.workspace_source } | Sort-Object)
    if (($sources -join ',') -ne 'active-workspace,app-history,app-history,app-history') {
        throw 'Live explanation is missing the workspace placement source.'
    }
    Record-Pass 'redacted report and live placement explanation for all owned windows'
    Test-WorkspaceDrop $b $c 'center'
    Test-WorkspaceDrop $b $c 'bottom'
    Record-Pass 'swap and split previews match frame placement, reject stale edits and support Undo'
    Test-WorkspaceDrag
    Wait-WorkspaceLayout

    foreach ($id in @($b,$c,$d)) {
        if ($id -eq $d) { Test-TileMinimum $a $d }
        $null = Invoke-Moon window $id move-to-workspace 2
        Wait-WorkspaceLayout
    }
    $alone = @(Invoke-Moon query windows | Where-Object visible)
    $entry = Invoke-Moon query desktop | Select-Object -ExpandProperty windows | Where-Object { [long]$_.id -eq $a }
    $monitor = Invoke-Moon query monitors | Where-Object { [string]$_.id -eq $entry.monitor_id }
    $area = $monitor.work_area
    if ($alone.Count -ne 1 -or $alone[0].id -ne $a -or $alone[0].rect.width -gt [Math]::Ceiling(400 * $monitor.scale) -or
        [Math]::Abs(2 * ($alone[0].rect.x - $area.x) + $alone[0].rect.width - $area.width) -gt 2) {
        throw 'Single-window width or center did not match its display.'
    }
    Record-Pass 'single-window width cap centers the last tile and hides three siblings'

    $beforeLoan = @(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress
    foreach ($return in @('manual','switch')) {
        $null = Invoke-Moon window $b borrow-here
        Wait-WorkspaceLayout
        $null = Invoke-Moon window $b focus
        Wait-WorkspaceLayout
        $catalog = Invoke-Moon query desktop
        $guest = @($catalog.windows | Where-Object { [long]$_.id -eq $b })
        $here = @(Invoke-Moon query windows | Where-Object visible)
        if ($catalog.active_workspace -ne '1' -or $guest.Count -ne 1 -or $guest[0].workspace -ne '2' -or
            $guest[0].state.borrowed_on -ne '1' -or !$guest[0].state.focused -or
            $here.Count -ne 2 -or $here.id -notcontains $a -or $here.id -notcontains $b) {
            throw 'Borrowing a hidden window changed its home or the active workspace.'
        }
        if ($return -eq 'manual') {
            $null = Invoke-Moon window $b return-borrowed
        } else {
            $null = Invoke-Moon workspace 2
            Wait-WorkspaceLayout
            $homeTiles = @(Invoke-Moon query windows | Where-Object visible)
            if ($homeTiles.Count -ne 3 -or $homeTiles.id -contains $a) { throw 'Leaving did not return the borrowed tile.' }
            $null = Invoke-Moon workspace 1
        }
        Wait-WorkspaceLayout
        if ((@(Invoke-Moon query windows | Sort-Object id) | ConvertTo-Json -Depth 8 -Compress) -ne $beforeLoan) {
            throw 'Returning a borrowed tile changed its neighbors or the original workspace.'
        }
    }
    Record-Pass 'borrowing and focusing a hidden tile preserves its home and both return paths restore all four frames'

    $null = Invoke-Moon window $a pin
    Wait-WorkspaceLayout
    $null = Invoke-Moon workspace 2
    Wait-WorkspaceLayout
    $catalog = Invoke-Moon query desktop
    if (@($catalog.windows | Where-Object { [long]$_.id -eq $a -and $_.state.pinned -and $_.state.visible }).Count -ne 1) {
        throw 'The pinned window was lost when switching workspaces.'
    }
    $null = Invoke-Moon window $b scratchpad-stash
    Wait-WorkspaceLayout
    $null = Invoke-Moon workspace 1
    Wait-WorkspaceLayout
    $null = Invoke-Moon window $b scratchpad-show
    Wait-WorkspaceLayout
    $visible = @(Invoke-Moon query windows | Where-Object visible)
    if ($visible.Count -ne 2 -or $visible.id -notcontains $a -or $visible.id -notcontains $b) {
        throw 'Showing a scratchpad changed the visibility of its peers.'
    }
    $null = Invoke-Moon workspace 2
    Wait-WorkspaceLayout
    $catalog = Invoke-Moon query desktop
    if (@($catalog.windows | Where-Object { [long]$_.id -eq $b -and $_.state.scratchpad -and !$_.state.scratchpad_shown -and !$_.state.visible }).Count -ne 1) {
        throw 'The scratchpad window did not return to hidden state.'
    }
    Record-Pass 'pinned and scratchpad windows follow their expected visibility on both pages'
}
