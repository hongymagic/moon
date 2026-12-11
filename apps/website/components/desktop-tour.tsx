"use client";

import { ArrowDownToLine, ArrowRight, Moon, X } from "lucide-react";
import {
  useCallback,
  useEffect,
  useReducer,
  useRef,
  useSyncExternalStore,
} from "react";
import type { CSSProperties, PointerEvent, ReactNode } from "react";
import {
  adjacentWorkspace,
  directionFromFocus,
  initialDesktop,
  otherTile,
  shortcutAction,
  updateDesktop,
  workspaceNumbers,
} from "./desktop-state";
import type { DesktopAction, Workspace, WorkspaceNumber } from "./desktop-state";
import { DesktopWindows, scenes, windowName } from "./desktop-windows";
import { referenceTitles, repository } from "./reference-panels";
import type { ReferencePanel } from "./reference-panels";
import styles from "./desktop-tour.module.css";

function readReference(): ReferencePanel | null {
  const hash = window.location.hash.slice(1);
  return Object.hasOwn(referenceTitles, hash) ? (hash as ReferencePanel) : null;
}

function subscribeToHash(listener: () => void) {
  window.addEventListener("hashchange", listener);
  return () => window.removeEventListener("hashchange", listener);
}

function dismissReference() {
  const { pathname, search } = window.location;
  window.history.replaceState(window.history.state, "", pathname + search);
  window.dispatchEvent(new Event("hashchange"));
}

function horizontalSwipe(start: { x: number; y: number }, x: number, y: number) {
  const distance = x - start.x;
  return Math.abs(distance) > 1.5 * Math.abs(y - start.y) ? distance : 0;
}

function Keys({ keys }: { keys: readonly string[] }) {
  return (
    <span className={styles.keys} aria-hidden="true">
      {keys.map((key) => <kbd key={key}>{key}</kbd>)}
    </span>
  );
}

function lessonFor(workspace: WorkspaceNumber, space: Workspace) {
  const direction = directionFromFocus(space);
  const letter = direction === "right" ? "L" : "H";
  const arrow = direction === "right" ? "ArrowRight" : "ArrowLeft";
  switch (workspace) {
    case 1:
      return {
        title: "Tile two windows",
        detail: space.secondOpen
          ? "Both windows are tiled. Close Field notes to give the editor the full workspace."
          : "Open Field notes. Moon will make room beside the editor.",
        button: space.secondOpen ? "Close Field notes" : "Open Field notes",
        action: { type: "open-notes" } as const,
      };
    case 2:
      return {
        title: "Move the focus",
        detail: "Give " + windowName(workspace, otherTile(space.focused)) + " the keyboard. Watch the orange border.",
        button: "Focus " + direction,
        action: { type: "focus", direction } as const,
        keys: ["Alt", letter],
        chord: "Alt+" + letter + " Alt+" + arrow,
      };
    case 3:
      return {
        title: "Swap two windows",
        detail: "Move the focused window " + direction + ". It keeps the keyboard after the swap.",
        button: "Move " + direction,
        action: { type: "move", direction } as const,
        keys: ["Alt", "Shift", letter],
        chord: "Alt+Shift+" + letter + " Alt+Shift+" + arrow,
      };
    case 4: {
      const floating = space.floating[space.focused];
      return {
        title: "Float a window",
        detail: floating
          ? "This window is floating above the workspace. Tile it to put it back beside the other window."
          : "Lift the focused window above the desktop. The other window fills the space it leaves.",
        button: floating ? "Tile focused window" : "Float focused window",
        action: { type: "float" } as const,
        keys: ["Alt", "Shift", "Space"],
        chord: "Alt+Shift+Space",
      };
    }
  }
}

function TourGuide({
  workspace,
  space,
  onAction,
  onSwitch,
}: {
  workspace: WorkspaceNumber;
  space: Workspace;
  onAction: (action: DesktopAction) => void;
  onSwitch: (workspace: WorkspaceNumber) => void;
}) {
  const lesson = lessonFor(workspace, space);
  const next = adjacentWorkspace(workspace, 1);

  return (
    <div className={styles.guide}>
      <div className={styles.guideBar}>
        <Moon size={15} aria-hidden="true" />
        <span>Moon tour</span>
        <span className={styles.step}>{workspace} / {workspaceNumbers.length}</span>
      </div>
      <div className={styles.guideBody}>
        <h2 id={"lesson-" + workspace}>{lesson.title}</h2>
        <p>{lesson.detail}</p>
        <div className={styles.lessonActions}>
          <button
            type="button"
            className={styles.primaryAction}
            onClick={() => onAction(lesson.action)}
            aria-keyshortcuts={lesson.chord}
          >
            {lesson.button}
          </button>
          {lesson.keys && <Keys keys={lesson.keys} />}
        </div>
      </div>
      <button
        type="button"
        className={styles.nextLesson}
        onClick={() => onSwitch(next)}
        aria-keyshortcuts={"Alt+" + next}
      >
        <span>{next === 1 ? "Back to Tiling" : "Next · " + scenes[next].name}</span>
        <Keys keys={["Alt", String(next)]} />
        <ArrowRight size={16} aria-hidden="true" />
      </button>
    </div>
  );
}

function SiteDock() {
  return (
    <nav className={styles.dock} aria-label="Moon website">
      <div className={styles.siteLinks}>
        <a href="#navigation">Desktop</a>
        <a href="#quick-start" aria-haspopup="dialog">Quick start</a>
        <a href="#shortcuts" aria-haspopup="dialog">Shortcuts</a>
        <a href="#settings" aria-haspopup="dialog">Settings</a>
      </div>
      <div className={styles.downloads} aria-label="Windows installers" role="group">
        <a href="/download"><ArrowDownToLine size={16} aria-hidden="true" /> Download x64</a>
        <a href="/download?arch=arm64"><ArrowDownToLine size={16} aria-hidden="true" /> Download Arm64</a>
      </div>
    </nav>
  );
}

export default function DesktopTour({
  wallpaper,
  referencePanels,
}: {
  wallpaper: ReactNode;
  referencePanels: Record<ReferencePanel, ReactNode>;
}) {
  const [desktop, dispatch] = useReducer(updateDesktop, initialDesktop);
  const reference = useSyncExternalStore(subscribeToHash, readReference, () => null);
  const workspaceButtons = useRef<Partial<Record<WorkspaceNumber, HTMLButtonElement | null>>>({});
  const viewport = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const touchStart = useRef<{ id: number; x: number; y: number } | null>(null);

  const goTo = useCallback((workspace: WorkspaceNumber) => {
    if (viewport.current?.contains(document.activeElement)) {
      workspaceButtons.current[workspace]?.focus({ preventScroll: true });
    }
    dispatch({ type: "workspace", workspace });
  }, []);

  useEffect(() => {
    const node = dialog.current;
    if (reference && node && !node.open) node.showModal();
    if (!reference && node?.open) node.close();
  }, [reference]);

  useEffect(() => {
    function onShortcut(event: KeyboardEvent) {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        dialog.current?.open ||
        (event.target instanceof Element &&
          event.target.closest("input, textarea, select, [contenteditable]"))
      ) {
        return;
      }

      const action = shortcutAction(event);
      if (!action || (action.type === "float" && desktop.active !== 4)) return;

      event.preventDefault();
      if (event.repeat) return;
      if (action.type === "workspace") {
        goTo(action.workspace);
      } else {
        dispatch(action);
      }
    }

    window.addEventListener("keydown", onShortcut);
    return () => window.removeEventListener("keydown", onShortcut);
  }, [desktop.active, goTo]);

  useEffect(() => {
    const node = viewport.current;
    if (!node) return;

    function trackSwipe(event: TouchEvent) {
      const start = touchStart.current;
      if (!start || event.touches.length !== 1) {
        touchStart.current = null;
        return;
      }

      const touch = event.touches[0];
      if (
        event.cancelable &&
        Math.abs(horizontalSwipe(start, touch.clientX, touch.clientY)) >= 12
      ) {
        // Claim the horizontal gesture so the browser can deliver the next tap.
        event.preventDefault();
      }
    }

    node.addEventListener("touchmove", trackSwipe, { passive: false });
    return () => node.removeEventListener("touchmove", trackSwipe);
  }, []);

  function startSwipe(event: PointerEvent<HTMLDivElement>) {
    if (
      event.pointerType === "touch" &&
      event.isPrimary &&
      event.target instanceof Element &&
      !event.target.closest("a, button")
    ) {
      touchStart.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
    }
  }

  function finishSwipe(event: PointerEvent<HTMLDivElement>) {
    const start = touchStart.current;
    touchStart.current = null;
    if (!start || start.id !== event.pointerId) return;

    const distance = horizontalSwipe(start, event.clientX, event.clientY);
    if (Math.abs(distance) >= 56) {
      goTo(adjacentWorkspace(desktop.active, distance < 0 ? 1 : -1));
    }
  }

  const activeSpace = desktop.spaces[desktop.active];

  return (
    <div className={styles.site}>
      <a className={styles.skip} href="#main">Skip to content</a>
      <header className={styles.bar}>
        <div className={styles.brand}>
          <img src="/icon.svg" alt="" width={30} height={30} />
          <h1>Moon<span> for Windows 11</span></h1>
        </div>
        <nav className={styles.workspaces} aria-label="Workspaces">
          {workspaceNumbers.map((workspace) => (
            <button
              type="button"
              key={workspace}
              ref={(button) => { workspaceButtons.current[workspace] = button; }}
              aria-keyshortcuts={"Alt+" + workspace}
              aria-pressed={workspace === desktop.active}
              aria-controls={"workspace-" + workspace}
              onClick={() => goTo(workspace)}
            >
              <span>{workspace}</span>{" "}
              <span className={styles.workspaceName}>{scenes[workspace].name}</span>
            </button>
          ))}
        </nav>
        <p className={styles.platform}>Windows 11 window manager</p>
      </header>

      <main id="main" tabIndex={-1}>
        <div id="navigation" className={styles.stage}>
          <div className={styles.wallpaper} aria-hidden="true">{wallpaper}</div>
          <div
            ref={viewport}
            className={styles.viewport}
            onPointerDown={startSwipe}
            onPointerUp={finishSwipe}
            onPointerCancel={() => { touchStart.current = null; }}
          >
            <div
              className={styles.barrel}
              style={{ "--turn": -90 * desktop.turn + "deg" } as CSSProperties}
            >
              {workspaceNumbers.map((workspace) => (
                <section
                  id={"workspace-" + workspace}
                  key={workspace}
                  aria-labelledby={"lesson-" + workspace}
                  inert={workspace !== desktop.active}
                  aria-hidden={workspace !== desktop.active || undefined}
                  className={styles.face}
                  style={{ "--face": (workspace - 1) * 90 + "deg" } as CSSProperties}
                >
                  <div className={styles.desk}>
                    <TourGuide
                      workspace={workspace}
                      space={desktop.spaces[workspace]}
                      onAction={dispatch}
                      onSwitch={goTo}
                    />
                    <DesktopWindows
                      workspace={workspace}
                      space={desktop.spaces[workspace]}
                      onSelect={(tile) => dispatch({ type: "select", tile })}
                    />
                  </div>
                </section>
              ))}
            </div>
          </div>
        </div>
        <p className={styles.srOnly} role="status" aria-atomic="true">
          Workspace {desktop.active}, {scenes[desktop.active].name}.{" "}
          {windowName(desktop.active, activeSpace.focused)}{" "}
          {activeSpace.floating[activeSpace.focused] ? "is floating and has focus." : "has focus."}{" "}
          {activeSpace.secondOpen ? "Two windows are open." : "One window is open."}{" "}
          {activeSpace.secondOpen && !activeSpace.floating.some(Boolean)
            ? "The focused window is on the " +
              (directionFromFocus(activeSpace) === "right" ? "left." : "right.")
            : null}
        </p>
      </main>

      <SiteDock />

      <footer className={styles.footer}>
        <div>
          <a href={repository}>GitHub</a>
          <a href={repository + "/releases/latest"}>Releases</a>
          <a href={repository + "/blob/main/LICENSE"}>MIT license</a>
        </div>
        <a href="https://science.nasa.gov/photojournal/nearside-spectacular/">Lunar image · NASA/GSFC/ASU</a>
      </footer>

      <dialog
        ref={dialog}
        className={styles.reference}
        aria-labelledby="reference-title"
        onCancel={(event) => {
          event.preventDefault();
          dismissReference();
        }}
      >
        {reference && (
          <>
            <div className={styles.referenceBar}>
              <h2 id="reference-title">{referenceTitles[reference]}</h2>
              <button type="button" aria-label="Close window" onClick={dismissReference}>
                <X size={20} aria-hidden="true" />
              </button>
            </div>
            <div className={styles.referenceBody}>{referencePanels[reference]}</div>
          </>
        )}
      </dialog>
    </div>
  );
}
