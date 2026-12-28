import { useRef, useState } from "react";
import type { Dispatch, PointerEvent } from "react";
import { arrange, dropZone, otherTile } from "./desktop-state";
import type { DesktopAction, DropZone, Tile, Workspace, WorkspaceNumber } from "./desktop-state";
import { WindowContent, WindowTitle, appName } from "./sample-apps";
import type { AppName } from "./sample-apps";
import styles from "./desktop-tour.module.css";

export const scenes = {
  1: { name: "Tile", apps: ["photo", "notes"] },
  2: { name: "Focus", apps: ["code", "terminal"] },
  3: { name: "Move", apps: ["notes", "photo"] },
  4: { name: "Float", apps: ["code", "notes"] },
} as const satisfies Record<WorkspaceNumber, { name: string; apps: [AppName, AppName] }>;

export function windowName(workspace: WorkspaceNumber, tile: Tile) {
  return appName(scenes[workspace].apps[tile]);
}

export function tileLayout(space: Workspace, tile: Tile) {
  return {
    "data-split": space.secondOpen && !space.floating.some(Boolean),
    "data-stacked": space.stacked,
    "data-last": (tile === 1) !== space.swapped,
    "data-floating": space.floating[tile],
    "data-focused": tile === space.focused,
  };
}

const hints = {
  center: "Swap",
  up: "Split above",
  down: "Split below",
  left: "Split left",
  right: "Split right",
};

type Drag = { id: number; source: Tile; start: Workspace };

export function DesktopWindows({
  workspace,
  space,
  dispatch,
}: {
  workspace: WorkspaceNumber;
  space: Workspace;
  dispatch: Dispatch<DesktopAction>;
}) {
  const windows = useRef<Array<HTMLElement | null>>([]);
  const drag = useRef<Drag | null>(null);
  const suppressPointerClick = useRef(false);
  const [preview, setPreview] = useState<{ tile: Tile; zone: DropZone } | null>(null);
  const split = space.secondOpen && !space.floating.some(Boolean);
  const draggable = split && workspace === 3;

  function cancel() {
    drag.current = null;
    setPreview(null);
  }

  function target(event: PointerEvent<HTMLButtonElement>) {
    const current = drag.current;
    if (!current || current.id !== event.pointerId || current.start !== space) return null;
    const bounds = windows.current[otherTile(current.source)]?.getBoundingClientRect();
    if (!bounds) return null;
    const zone = dropZone(
      (event.clientX - bounds.left) / bounds.width,
      (event.clientY - bounds.top) / bounds.height,
    );
    return zone && { tile: current.source, zone };
  }

  const planned = preview && arrange(space, preview.tile, preview.zone);

  return (
    <div className={styles.tiles} data-draggable={draggable}>
      {([0, 1] as const).map((tile) => {
        const app = scenes[workspace].apps[tile];
        const closed = tile === 1 && !space.secondOpen;
        const focused = tile === space.focused;
        return (
          <article
            key={tile}
            ref={(el) => {
              windows.current[tile] = el;
            }}
            className={styles.tile}
            inert={closed}
            {...tileLayout(space, tile)}
            data-closed={closed}
          >
            <button
              type="button"
              className={styles.titlebar}
              aria-label={"Focus " + appName(app)}
              aria-pressed={focused}
              onClick={(event) => {
                if (event.detail === 0 || !suppressPointerClick.current) {
                  dispatch({ type: "select", tile });
                }
              }}
              onPointerDown={(event) => {
                if (!draggable || !event.isPrimary || event.button !== 0) return;
                // Capture can deliver a click even on a canceled or off-target drop.
                // Only a release over this title bar counts as a pointer selection.
                suppressPointerClick.current = true;
                event.currentTarget.focus({ preventScroll: true });
                event.currentTarget.setPointerCapture(event.pointerId);
                drag.current = { id: event.pointerId, source: tile, start: space };
              }}
              onPointerMove={(event) => {
                if (drag.current?.id !== event.pointerId) return;
                const next = target(event);
                if (next?.zone !== preview?.zone) setPreview(next);
              }}
              onPointerUp={(event) => {
                if (drag.current?.id !== event.pointerId) return;
                const drop = target(event);
                suppressPointerClick.current = !event.currentTarget.contains(
                  document.elementFromPoint(event.clientX, event.clientY),
                );
                cancel();
                if (drop) dispatch({ type: "place", ...drop });
              }}
              onKeyDown={(event) => {
                if (event.key === "Escape") cancel();
              }}
              onBlur={cancel}
              onLostPointerCapture={cancel}
            >
              <WindowTitle app={app} />
            </button>
            <WindowContent app={app} />
          </article>
        );
      })}
      {preview && planned && (
        <div
          className={styles.drop}
          data-split="true"
          data-stacked={planned.stacked}
          data-last={(preview.tile === 1) !== planned.swapped}
          aria-hidden="true"
        >
          <span>{hints[preview.zone]}</span>
        </div>
      )}
    </div>
  );
}
