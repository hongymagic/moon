"use client";

import { Expand } from "lucide-react";
import { useState } from "react";
import styles from "./reference-panels.module.css";

const screens = [
  {
    name: "Overview",
    file: "/screens/overview.webp",
    text: "Find a window across workspaces. Open Options to see why Moon placed it there and what changed since it opened.",
    alt: "Moon Overview with Code and Arc arranged across two workspaces.",
  },
  {
    name: "Shortcuts",
    file: "/screens/shortcuts.webp",
    text: "Change an existing shortcut or assign a new one to balance splits, cycle windows or call up the scratchpad.",
    alt: "Moon Shortcuts filtered to focus commands and their Alt key combinations.",
  },
  {
    name: "Appearance",
    file: "/screens/appearance.webp",
    text: "Preview your theme and focus border before saving. In Desktop bar, choose whether hovering a workspace shows its layout.",
    alt: "Moon Appearance showing the focus border preview and Light, Dark and System options.",
  },
];

export default function SettingsGallery() {
  const [selected, setSelected] = useState(0);

  return (
    <div className={styles.gallery}>
      <div className={styles.choices} role="group" aria-label="Moon Settings previews">
        {screens.map(({ name, text }, index) => (
          <button
            key={name}
            type="button"
            aria-pressed={index === selected}
            aria-controls="settings-preview"
            onClick={() => setSelected(index)}
          >
            <span>{name}</span>
            <span>{text}</span>
          </button>
        ))}
        <div className={styles.caption} role="status">
          {screens.map(({ name, text }, index) => (
            <span key={name} aria-hidden={index !== selected}>
              {text}
            </span>
          ))}
        </div>
      </div>
      <div id="settings-preview" className={styles.shots}>
        {screens.map(({ name, file, alt }, index) => (
          <a
            key={name}
            href={file}
            target="_blank"
            rel="noreferrer"
            aria-label={"Open " + name + " screenshot full size in a new tab"}
            aria-hidden={selected !== index}
            tabIndex={selected === index ? 0 : -1}
            data-active={selected === index}
          >
            <img src={file} width={1680} height={1140} loading="lazy" alt={alt} />
            <span>
              <Expand aria-hidden="true" size={17} />
            </span>
          </a>
        ))}
      </div>
      <noscript>
        {screens.map(({ name, file }) => (
          <p key={name}>
            <a href={file}>View the {name} screenshot</a>
          </p>
        ))}
      </noscript>
    </div>
  );
}
