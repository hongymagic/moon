"use client";

import { ArrowLeft, ArrowRight, Columns2, RotateCcw, Rows2, Undo2 } from "lucide-react";
import { useEffect, useReducer, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent, PointerEvent } from "react";
import {
  adjacentWorkspace,
  directionFromFocus,
  initialDesktop,
  otherTile,
  shortcutAction,
  updateDesktop,
  workspaceNumbers,
} from "./desktop-state";
import type { Workspace, WorkspaceNumber } from "./desktop-state";
import { DesktopWindows, scenes, tileLayout, windowName } from "./desktop-windows";
import styles from "./desktop-tour.module.css";

function lessonFor(workspace: WorkspaceNumber, space: Workspace) {
  const direction = directionFromFocus(space);
  const letter = { right: "L", left: "H", up: "K", down: "J" }[direction];
  switch (workspace) {
    case 1:
      return {
        title: "Open a second window",
        detail: space.secondOpen
          ? "Both apps fit. Close Field notes and watch the photo expand."
          : "Open Field notes to see Moon make space beside your photo.",
        button: space.secondOpen ? "Close Field notes" : "Open Field notes",
        action: { type: "open-notes" } as const,
      };
    case 2:
      return {
        title: "Follow the border",
        detail:
          "The orange border shows who has the keyboard. Move focus to " +
          windowName(workspace, otherTile(space.focused)) +
          ".",
        button: "Focus " + direction,
        action: { type: "focus", direction } as const,
        keys: "Alt+" + letter,
      };
    case 3:
      return {
        title: "Move a tile",
        detail:
          "Drag a title bar to the other tile. Drop in the middle to swap, or at an edge to split. Esc cancels.",
        button: "Move " + direction,
        action: { type: "move", direction } as const,
        keys: "Alt+Shift+" + letter,
      };
    case 4: {
      const floating = space.floating[space.focused];
      return {
        title: "Float a window",
        detail: floating
          ? "The other tile fills the gap. Put the floating window back to share the space."
          : "Lift the focused window above the other app without switching workspaces.",
        button: floating ? "Tile window" : "Float window",
        action: { type: "float" } as const,
        keys: "Alt+Shift+Space",
      };
    }
  }
}

export default function DesktopTour() {
  const [desktop, dispatch] = useReducer(updateDesktop, initialDesktop);
  const buttons = useRef<Array<HTMLButtonElement | null>>([]);
  const [peek, setPeek] = useState<WorkspaceNumber | null>(null);
  const swipe = useRef<{ id: number; x: number; y: number } | null>(null);
  const { active, spaces } = desktop;
  const space = spaces[active];
  const lesson = lessonFor(active, space);
  const next = adjacentWorkspace(active, 1);
  const GuideIcon = space.guideOnRight ? ArrowLeft : ArrowRight;
  const axis = directionFromFocus(space);
  const otherSide = { left: "right", right: "left", up: "bottom", down: "top" }[axis];

  useEffect(() => {
    if (!peek) return;
    function dismiss(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape") setPeek(null);
    }
    window.addEventListener("keydown", dismiss);
    return () => window.removeEventListener("keydown", dismiss);
  }, [peek]);

  function goTo(workspace: WorkspaceNumber) {
    buttons.current[workspace]?.focus({ preventScroll: true });
    setPeek(null);
    dispatch({ type: "workspace", workspace });
  }

  // Browser and OS shortcuts still work everywhere outside the playground.
  function onShortcut(event: KeyboardEvent) {
    if (event.defaultPrevented || event.nativeEvent.isComposing) return;
    const action = shortcutAction(event);
    if (!action || (action.type === "float" && active !== 4)) return;
    event.preventDefault();
    if (event.repeat) return;
    if (action.type === "workspace") goTo(action.workspace);
    else dispatch(action);
  }

  function startSwipe(event: PointerEvent) {
    if (
      event.pointerType !== "touch" ||
      !event.isPrimary ||
      !(event.target instanceof Element) ||
      event.target.closest("button")
    ) {
      swipe.current = null;
      return;
    }
    swipe.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
  }

  function finishSwipe(event: PointerEvent) {
    const start = swipe.current;
    swipe.current = null;
    if (start?.id !== event.pointerId) return;
    const dx = event.clientX - start.x;
    if (Math.abs(dx) >= 56 && Math.abs(dx) > 1.5 * Math.abs(event.clientY - start.y)) {
      goTo(adjacentWorkspace(active, dx < 0 ? 1 : -1));
    }
  }

  return (
    <section
      className={styles.tour}
      id="navigation"
      tabIndex={-1}
      aria-labelledby="playground-title"
      onKeyDown={onShortcut}
    >
      <div className={styles.intro}>
        <div>
          <p className="eyebrow">Interactive playground</p>
          <h2 id="playground-title">Try Moon.</h2>
        </div>
        <p>
          <span className={styles.hoverTip}>Hover over a workspace to preview it. </span>Select a
          lesson to try the shortcuts here in your browser.
        </p>
      </div>
      <noscript>
        This interactive demo needs JavaScript. You can still use the{" "}
        <a href="#shortcuts">shortcut guide</a> below.
      </noscript>

      <div className={styles.desktop}>
        <div className={styles.bar}>
          <img src="/icon.svg" alt="" width="32" height="32" />
          <div role="group" aria-label="Demo workspaces" className={styles.spaces}>
            {workspaceNumbers.map((number) => (
              <button
                type="button"
                key={number}
                ref={(element) => {
                  buttons.current[number] = element;
                }}
                aria-keyshortcuts={"Alt+" + number}
                aria-pressed={number === active}
                aria-controls={"workspace-" + number}
                onPointerEnter={(event) => {
                  if (event.pointerType !== "touch") setPeek(number);
                }}
                onPointerLeave={() => setPeek(null)}
                onFocus={(event) => {
                  if (event.currentTarget.matches(":focus-visible")) setPeek(number);
                }}
                onBlur={() => setPeek(null)}
                onClick={() => goTo(number)}
              >
                <span>{number}</span> {scenes[number].name}
                {peek === number && number !== active && <WorkspaceMap space={spaces[number]} />}
              </button>
            ))}
          </div>
          <button
            className={styles.reset}
            aria-label="Reset playground"
            title="Reset playground"
            type="button"
            onClick={() => dispatch({ type: "reset" })}
          >
            <RotateCcw size={16} aria-hidden="true" />
          </button>
        </div>

        <div
          className={styles.body}
          data-guide-right={space.guideOnRight}
          onPointerDown={startSwipe}
          onPointerUp={finishSwipe}
          onPointerCancel={() => {
            swipe.current = null;
          }}
        >
          <div className={styles.guide}>
            <div className={styles.topline}>
              <span>Lesson 0{active} / 04</span>
              <button
                type="button"
                className={styles.placeGuide}
                aria-label={"Move guide " + (space.guideOnRight ? "left" : "right")}
                onClick={() => dispatch({ type: "move-guide" })}
              >
                <GuideIcon size={16} aria-hidden="true" />
              </button>
            </div>
            <h3>{lesson.title}</h3>
            <p>{lesson.detail}</p>
            <div className={styles.commands}>
              <button
                className={styles.apply}
                type="button"
                onClick={() => dispatch(lesson.action)}
                aria-keyshortcuts={lesson.keys}
              >
                {lesson.button}
              </button>
              {lesson.keys && <kbd>{lesson.keys.replaceAll("+", " + ")}</kbd>}
            </div>
            {active === 3 && (
              <div className={styles.extra}>
                <button
                  type="button"
                  onClick={() =>
                    dispatch({
                      type: "place",
                      tile: space.focused,
                      zone: space.stacked ? "left" : "up",
                    })
                  }
                >
                  {space.stacked ? <Columns2 size={15} /> : <Rows2 size={15} />}
                  {space.stacked ? "Side by side" : "Stack"}
                </button>
                <button
                  type="button"
                  aria-keyshortcuts="Control+Alt+Z"
                  disabled={!space.undo}
                  onClick={() => dispatch({ type: "undo" })}
                >
                  <Undo2 size={15} /> Undo
                </button>
              </div>
            )}
            <button type="button" className={styles.next} onClick={() => goTo(next)}>
              {next === 1 ? "Back to Tiling" : "Next · " + scenes[next].name}
              <kbd>Alt + {next}</kbd>
              <ArrowRight size={16} aria-hidden="true" />
            </button>
          </div>

          <div className={styles.viewport}>
            <div
              className={styles.barrel}
              style={{ "--turn": -90 * desktop.turn + "deg" } as CSSProperties}
            >
              {workspaceNumbers.map((number) => (
                <div
                  key={number}
                  className={styles.face}
                  id={"workspace-" + number}
                  inert={active !== number}
                  aria-hidden={active !== number || undefined}
                  style={{ "--face": (number - 1) * 90 + "deg" } as CSSProperties}
                >
                  <DesktopWindows workspace={number} space={spaces[number]} dispatch={dispatch} />
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
      <p className="sr-only" role="status" aria-atomic="true">
        Workspace {active}. {windowName(active, space.focused)} has focus.{" "}
        {space.floating[space.focused]
          ? "Floating."
          : space.secondOpen
            ? space.floating.some(Boolean)
              ? "Tiled under a floating window."
              : "Tiled at the " + otherSide + "."
            : "One window open."}
      </p>
    </section>
  );
}

// Use the same split and floating geometry as the desktop. Like the native
// hover preview, the map contains no window contents.
function WorkspaceMap({ space }: { space: Workspace }) {
  return (
    <span className={styles.map} aria-hidden="true">
      <span className={styles.tiles}>
        {([0, 1] as const).map(
          (tile) =>
            (tile === 0 || space.secondOpen) && (
              <i key={tile} className={styles.tile} {...tileLayout(space, tile)} />
            ),
        )}
      </span>
    </span>
  );
}
