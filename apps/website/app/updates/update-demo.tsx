"use client";

import {
  ArrowLeftRight,
  ArrowRight,
  Check,
  CircleCheck,
  Download,
  Hourglass,
  Monitor,
  Pause,
  Play,
  RefreshCw,
  Repeat2,
  RotateCcw,
  ShieldCheck,
} from "lucide-react";
import Image from "next/image";
import { useEffect, useReducer, useRef, useState } from "react";
import { initialDesktop, updateDesktop } from "../../components/desktop-state";
import { appName, WindowContent, WindowTitle } from "../../components/sample-apps";
import moon from "../../public/moonrise.webp";
import styles from "./update-demo.module.css";

const steps = [
  {
    label: "Check",
    icon: Download,
    title: "A new release is available",
    description:
      "Moon checks GitHub for a newer stable release. It picks the installer for your edition of Moon and your PC’s processor.",
  },
  {
    label: "Verify",
    icon: ShieldCheck,
    title: "Release verified",
    description:
      "Moon checks the release signature, then matches the download’s size, checksum and version against the signed details.",
  },
  {
    label: "Wait",
    icon: Hourglass,
    title: "Waiting for a quiet moment",
    description:
      "The new files are in place. Your current version keeps running until you pause on an unlocked desktop, outside a drag, game or presentation.",
  },
  {
    label: "Hand off",
    icon: Repeat2,
    title: "Passing control",
    description:
      "The new Moon checks your monitors, settings and open windows. Once it’s ready, the old one saves the latest layout and passes control.",
  },
  {
    label: "Ready",
    icon: CircleCheck,
    title: "New version running",
    description:
      "The new version takes over the same windows, workspaces and keyboard focus. Even an unsaved draft in Moon Settings can stay open.",
  },
] as const;

const introduction = {
  title: "Current version running",
  icon: Monitor,
  description:
    "Moon updates in the background without a manual restart. Try switching workspaces or swapping windows during this demo.",
};

const workspaces = [
  { name: "Photo", number: 1, apps: ["photo", "notes"] },
  { name: "Code", number: 2, apps: ["code", "terminal"] },
] as const;

function TransferPath({ progress }: { progress: number }) {
  const arc = "M15 86 Q300 -60 585 86";
  return (
    <svg
      className={styles.orbit}
      aria-hidden="true"
      viewBox="0 0 600 100"
      fill="none"
      strokeLinecap="round"
    >
      <path d={arc} stroke="#ffe4cd" strokeOpacity=".52" strokeWidth="1.25" />
      <path
        d={arc}
        pathLength="1"
        stroke="#ffb678"
        strokeWidth="2"
        strokeDasharray="1"
        strokeDashoffset={1 - progress}
      />
      <path
        d={arc}
        pathLength="1"
        stroke="#fff9e7"
        strokeWidth="10"
        strokeDasharray=".001 2"
        strokeDashoffset={-progress * 0.999}
      />
    </svg>
  );
}

// Keep the example desktop mounted throughout the handoff. Playback never
// owns or resets the workspace, layout or focus the visitor has chosen.
function DemoDesktop({ step }: { step: number }) {
  const [desktop, dispatch] = useReducer(updateDesktop, initialDesktop, (start) =>
    updateDesktop(start, { type: "open-notes" }),
  );
  const space = desktop.spaces[desktop.active];
  const { apps, name } = workspaces[desktop.active - 1];
  const { icon: Icon, title } = steps[step - 1] ?? introduction;

  return (
    <div className={styles.scene} data-stage={step}>
      <div className={styles.sky} aria-hidden="true">
        <Image alt="" src={moon} unoptimized loading="eager" fetchPriority="high" />
      </div>
      <TransferPath progress={step / steps.length} />
      <div className={styles.display} role="group" aria-label="Demo desktop">
        <div className={styles.bar}>
          <img src="/icon.svg" alt="" width="24" height="24" />
          {workspaces.map(({ name, number }) => (
            <button
              type="button"
              key={name}
              aria-pressed={desktop.active === number}
              onClick={() => dispatch({ type: "workspace", workspace: number })}
            >
              <span>{number}</span> {name}
            </button>
          ))}
          <button
            type="button"
            className={styles.swap}
            aria-label="Swap windows"
            onClick={() => dispatch({ type: "place", tile: space.focused, zone: "center" })}
          >
            <ArrowLeftRight aria-hidden="true" size={16} /> <span>Swap</span>
          </button>
        </div>
        <div className={styles.windows} data-swapped={space.swapped}>
          {([0, 1] as const).map((tile) => {
            const app = apps[tile];
            return (
              <div className={styles.window} key={app} data-focused={tile === space.focused}>
                <WindowTitle app={app} />
                <WindowContent app={app} />
                <button
                  type="button"
                  aria-label={"Focus " + appName(app)}
                  aria-pressed={tile === space.focused}
                  onClick={() => dispatch({ type: "select", tile })}
                />
              </div>
            );
          })}
        </div>
        <span role="status" className="sr-only">
          {name} workspace. {appName(apps[Number(space.swapped)])} on the left.{" "}
          {appName(apps[space.focused])} has focus.
        </span>
      </div>
      <div className={styles.signal} key={step}>
        <Icon size={18} aria-hidden="true" />
        {title}
      </div>
    </div>
  );
}

const stepDuration = 6000;

export default function UpdateDemo() {
  const [step, setStep] = useState(0);
  const [playing, setPlaying] = useState(false);
  const resume = useRef({ step: 0, remaining: stepDuration });
  const controls = useRef<HTMLDivElement>(null);
  const finished = step === steps.length;
  const label = playing ? "Pause" : finished ? "Replay" : step ? "Resume" : "Play demo";
  const Control = playing ? Pause : finished ? RotateCcw : Play;

  useEffect(() => {
    if (!playing) {
      if (resume.current.step !== step) resume.current = { step, remaining: stepDuration };
      return;
    }
    const remaining = resume.current.step === step ? resume.current.remaining : stepDuration;
    const start = performance.now();
    const timer = window.setTimeout(() => {
      setStep(step + 1);
      if (step + 1 === steps.length) setPlaying(false);
    }, remaining);
    function pauseIfHidden() {
      if (document.hidden) setPlaying(false);
    }
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) setPlaying(false);
    });
    observer.observe(controls.current!);
    document.addEventListener("visibilitychange", pauseIfHidden);
    return () => {
      window.clearTimeout(timer);
      observer.disconnect();
      document.removeEventListener("visibilitychange", pauseIfHidden);
      resume.current = { step, remaining: Math.max(0, remaining - (performance.now() - start)) };
    };
  }, [step, playing]);

  function select(next: number) {
    setStep(next);
    setPlaying(false);
  }

  return (
    <section className={styles.demo} id="walkthrough" aria-labelledby="update-title">
      <div className={styles.stage}>
        <div className={styles.heading}>
          <p className="eyebrow">
            <RefreshCw size={17} aria-hidden="true" /> Automatic updates
          </p>
          <h1 id="update-title">
            Moon updates.
            <br />
            <span>You keep working.</span>
          </h1>
        </div>
        <DemoDesktop step={step} />
        <div className={styles.explain}>
          <div className={styles.caption} aria-live="polite" aria-atomic="true">
            {[introduction, ...steps].map(({ title, description }, index) => (
              <p key={title} aria-hidden={step !== index}>
                <span className="sr-only">{title}. </span>
                {description}
              </p>
            ))}
          </div>
          <div ref={controls} className={styles.controls}>
            <button
              type="button"
              className={"pill " + styles.play}
              onClick={() => {
                if (!step || finished) setStep(1);
                setPlaying(!playing);
              }}
            >
              <Control size={17} aria-hidden="true" fill={finished ? "none" : "currentColor"} />
              {label}
            </button>
            <button
              type="button"
              className={styles.next}
              onClick={() => select(finished ? 0 : step + 1)}
            >
              {finished ? "Start over" : "Next step"} <ArrowRight size={17} aria-hidden="true" />
            </button>
          </div>
        </div>
        <div className={styles.timeline} role="group" aria-label="Update steps">
          {steps.map(({ label }, index) => {
            const position = index + 1;
            const done = position < step || finished;
            return (
              <button
                type="button"
                key={label}
                aria-current={position === step ? "step" : undefined}
                data-done={done}
                onClick={() => select(position)}
              >
                <span className={styles.track}>
                  {position === step && !done && (
                    <span
                      style={{
                        animationDuration: stepDuration + "ms",
                        animationPlayState: playing ? "running" : "paused",
                      }}
                    />
                  )}
                </span>
                <span className={styles.index} aria-hidden="true">
                  {done ? <Check size={16} /> : "0" + position}
                </span>
                {label}
              </button>
            );
          })}
        </div>
        <noscript>
          <ol className={styles.transcript}>
            {steps.map(({ label, description }) => (
              <li key={label}>
                <strong>{label}.</strong> {description}
              </li>
            ))}
          </ol>
        </noscript>
      </div>
    </section>
  );
}
