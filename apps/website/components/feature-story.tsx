"use client";

import {
  ArrowLeftRight,
  ArrowRight,
  BatteryFull,
  Columns2,
  Eye,
  EyeOff,
  Monitor,
  PanelsTopLeft,
  Pin,
  Rows2,
  Volume2,
  Wifi,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { shortcutAction } from "./desktop-state";
import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { WindowContent, WindowTitle } from "./sample-apps";
import type { AppName } from "./sample-apps";
import styles from "./feature-story.module.css";

type Layout = "columns" | "swapped" | "rows";
type Board = "Photo" | "Code";
type Notes = "tiled" | "pinned" | "hidden" | "scratchpad";
type Scene = { layout: Layout; board: Board; notes: Notes };
type Chapter = {
  id: string;
  icon: LucideIcon;
  label: string;
  title: ReactNode;
  body: ReactNode;
  scene: Scene;
  controls: ReactNode;
};

function Preview({ scene }: { scene: Scene }) {
  const { layout, board, notes } = scene;
  const code = board === "Code";
  const floating = notes === "pinned" || notes === "scratchpad";
  const apps: AppName[] = code ? ["code", "terminal"] : ["photo"];
  if (notes !== "hidden" && (!code || floating)) apps.push("notes");

  return (
    <div className={styles.screen} aria-hidden="true" data-board={board}>
      <div className={styles.bar}>
        <img src="/icon.svg" width={22} height={22} alt="" />
        <span data-active={!code}>1 Photo</span>
        <span data-active={code}>2 Code</span>
        <Wifi />
        <Volume2 />
        <BatteryFull /> 10:24
      </div>
      <div
        className={styles.windows}
        data-layout={code || notes !== "tiled" ? "columns" : layout}
        data-single={!code && notes !== "tiled"}
      >
        {apps.map((app) => (
          <div
            className={styles.app}
            data-focus={app === (floating ? "notes" : apps[0])}
            data-floating={app === "notes" && floating}
            key={app}
          >
            <WindowTitle app={app} pinned={app === "notes" && notes === "pinned"} />
            <WindowContent app={app} />
          </div>
        ))}
      </div>
    </div>
  );
}

const layouts = [
  { value: "columns", title: "Side by side", icon: Columns2 },
  { value: "swapped", title: "Swap", icon: ArrowLeftRight },
  { value: "rows", title: "Stack", icon: Rows2 },
] as const;

const boards = ["Photo", "Code"] as const;

function describe({ layout, board, notes }: Scene) {
  if (notes === "tiled") {
    if (board === "Code") return "Code workspace. The editor is beside the terminal.";
    if (layout === "rows") return "Photo workspace. The photo is above the notes.";
    return "Photo workspace. The photo is on the " + (layout === "columns" ? "left." : "right.");
  }
  const state = {
    pinned: "pinned over the apps",
    hidden: "hidden in the scratchpad",
    scratchpad: "visible from the scratchpad",
  };
  return board + " workspace. Field notes are " + state[notes] + ".";
}

export default function FeatureStory() {
  const [active, setActive] = useState(0);
  const [layout, setLayout] = useState<Layout>("columns");
  const [board, setBoard] = useState<Board>("Code");
  const [background, setBackground] = useState<Board>("Photo");
  const [notes, setNotes] = useState<Notes>("pinned");
  const chapters = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const steps = Array.from(chapters.current!.children);
    // A narrow band at the centre of the viewport picks the relevant chapter
    // on a long scroll, a jump link, and browser Back. No scroll interception.
    let observer: IntersectionObserver;
    function observe() {
      observer?.disconnect();
      const inset = Math.max(0, Math.floor(window.innerHeight / 2) - 1);
      observer = new IntersectionObserver(
        (entries) => {
          for (const entry of entries) {
            if (entry.isIntersecting) setActive(steps.indexOf(entry.target));
          }
        },
        { rootMargin: "-" + inset + "px 0px" },
      );
      steps.forEach((step) => observer.observe(step));
    }
    observe();
    window.addEventListener("resize", observe);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", observe);
    };
  }, []);

  const chaptersData: Chapter[] = [
    {
      id: "tiling",
      icon: PanelsTopLeft,
      label: "Automatic tiling",
      title: (
        <>
          Open an app.
          <br />
          <span>The rest fit.</span>
        </>
      ),
      body: (
        <>
          Moon makes space as windows open and close. In Overview, drop a tile in the center to
          swap, or on an edge to split.
        </>
      ),
      scene: { board: "Photo", layout, notes: "tiled" },
      controls: layouts.map(({ title, value, icon: Icon }) => (
        <button
          type="button"
          key={value}
          aria-pressed={layout === value}
          onClick={() => setLayout(value === "swapped" && layout === value ? "columns" : value)}
        >
          <Icon />
          {title}
        </button>
      )),
    },
    {
      id: "workspaces",
      icon: Monitor,
      label: "Saved workspaces",
      title: (
        <>
          Right where
          <br />
          <span>you left it.</span>
        </>
      ),
      body: (
        <>
          Choose <strong>Apps on switch</strong> in Settings → Workspaces. Switch back and Moon
          opens missing apps in the last layout you used together.
        </>
      ),
      scene: { board, layout, notes: "tiled" },
      controls: boards.map((name, index) => (
        <button
          type="button"
          key={name}
          aria-pressed={board === name}
          aria-keyshortcuts={"Alt+" + (index + 1)}
          onKeyDown={(event) => {
            const action = shortcutAction(event);
            if (action?.type !== "workspace" || action.workspace > boards.length) return;
            event.preventDefault();
            setBoard(boards[action.workspace - 1]);
          }}
          onClick={() => setBoard(name)}
        >
          <kbd>Alt + {index + 1}</kbd>
          {name}
        </button>
      )),
    },
    {
      id: "scratchpad",
      icon: Pin,
      label: "Pins & scratchpad",
      title: (
        <>
          One window.
          <br />
          <span>Any workspace.</span>
        </>
      ),
      body: (
        <>
          Pin your notes to keep them visible as you switch workspaces. Stash them in the scratchpad
          and bring them back when you need them.
        </>
      ),
      scene: { board: background, layout, notes },
      controls: (
        <>
          <button
            type="button"
            onClick={() => {
              setBackground(background === "Photo" ? "Code" : "Photo");
              if (notes === "scratchpad") setNotes("hidden");
            }}
          >
            Switch to {background === "Photo" ? "Code" : "Photo"} <ArrowRight />
          </button>
          {notes === "hidden" ? (
            <button type="button" onClick={() => setNotes("scratchpad")}>
              <Eye /> Show notes
            </button>
          ) : (
            <button type="button" onClick={() => setNotes("hidden")}>
              <EyeOff /> Stash notes
            </button>
          )}
          {notes === "scratchpad" && (
            <button type="button" onClick={() => setNotes("pinned")}>
              <Pin /> Pin notes
            </button>
          )}
        </>
      ),
    },
  ];

  return (
    <section aria-label="Moon features" id="features" className={styles.story}>
      <div className={styles.chapters} ref={chapters}>
        {chaptersData.map(({ id, icon: Icon, label, title, body, scene, controls }, index) => (
          <section key={id} id={id} aria-labelledby={id + "-title"} className={styles.chapter}>
            <div className="eyebrow">
              <Icon size={18} aria-hidden="true" /> {label}
            </div>
            <h2 id={id + "-title"}>{title}</h2>
            <p>{body}</p>
            <div className={styles.inline}>
              <Preview scene={scene} />
            </div>
            <div
              className={styles.controls}
              role="group"
              aria-label={label + " preview"}
              onClick={() => setActive(index)}
              onFocus={() => setActive(index)}
            >
              {controls}
            </div>
            <span className="sr-only" role="status">
              {describe(scene)}
            </span>
          </section>
        ))}
      </div>
      <div className={styles.stage} aria-hidden="true">
        <Preview scene={chaptersData[active].scene} />
      </div>
    </section>
  );
}
