"use client";

import { ArrowRight, Gamepad2, RotateCcw, ShieldX, WifiOff } from "lucide-react";
import { useState } from "react";
import styles from "./page.module.css";

const cases = [
  {
    label: "I’m playing a game",
    icon: Gamepad2,
    title: "Moon waits.",
    body: "You keep playing on the current version. Moon also waits during a drag, a full-screen presentation or a password prompt. It checks again once your unlocked desktop is quiet.",
  },
  {
    label: "I’m offline",
    icon: WifiOff,
    title: "Moon tries again later.",
    body: "Your windows still tile offline. Moon tries again automatically, starting after about 15 minutes. If the connection stays down, checks gradually spread out to roughly four hours apart.",
  },
  {
    label: "The download fails a check",
    icon: ShieldX,
    title: "Moon rejects the download.",
    body: "If the signature is invalid or the file doesn’t match the signed release, Moon won’t run that installer. Your current version stays in charge.",
  },
  {
    label: "The new version won’t start",
    icon: RotateCcw,
    title: "The old Moon steps back in.",
    body: "The previous version keeps control until its replacement is ready. If startup fails during the switch, the old version can resume your session and a later release can deliver a fix.",
  },
] as const;

export default function Recovery() {
  const [selected, setSelected] = useState(0);
  const Icon = cases[selected].icon;
  return (
    <section className={styles.recovery} id="recovery" aria-labelledby="recovery-title">
      <div className={styles.split}>
        <div>
          <h2 id="recovery-title">What if…</h2>
          <div className={styles.options} role="group" aria-label="Update scenarios">
            {cases.map(({ label, icon: Symbol }, index) => (
              <button
                type="button"
                key={label}
                aria-pressed={selected === index}
                onClick={() => setSelected(index)}
              >
                <Symbol size={20} aria-hidden="true" />
                {label}
                <ArrowRight size={18} aria-hidden="true" />
              </button>
            ))}
          </div>
        </div>
        <div className={styles.outcome}>
          <div
            className={styles.route}
            key={selected}
            data-return={selected === cases.length - 1}
            aria-hidden="true"
          >
            <div className={styles.owner}>
              <img src="/icon.svg" alt="" width={44} height={44} />
            </div>
            <div className={styles.path}>
              <span />
            </div>
            <div className={styles.interrupt}>
              <Icon size={30} strokeWidth={1.75} />
            </div>
            <div className={styles.pending} />
            <div className={styles.successor}>
              <img src="/icon.svg" alt="" width={44} height={44} />
            </div>
            <span>Current version</span>
            <span>New version</span>
          </div>
          <div className={styles.answers} role="status" aria-atomic="true">
            {cases.map(({ label, title, body }, index) => (
              <article key={label} data-active={index === selected}>
                <p className={styles.condition}>{label}</p>
                <h3>{title}</h3>
                <p>{body}</p>
              </article>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
