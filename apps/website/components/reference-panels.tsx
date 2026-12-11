import styles from "./desktop-tour.module.css";

export const repository = "https://github.com/hongymagic/moon";
const docs = repository + "/blob/main/docs";

export const referenceTitles = {
  "quick-start": "Install Moon",
  shortcuts: "Moon shortcuts",
  settings: "Moon Settings",
} as const;

export type ReferencePanel = keyof typeof referenceTitles;

const shortcutRows: ReadonlyArray<{ label: string; keys: readonly string[] }> = [
  { label: "Focus left or right", keys: ["Alt", "H / L"] },
  { label: "Move a window left or right", keys: ["Alt", "Shift", "H / L"] },
  { label: "Switch workspaces", keys: ["Alt", "1–9, 0"] },
  { label: "Toggle floating", keys: ["Alt", "Shift", "Space"] },
  { label: "Find an open window", keys: ["Ctrl", "Alt", "Space"] },
  { label: "Undo a layout change", keys: ["Ctrl", "Alt", "Z"] },
];

const settingsScreens = [
  {
    name: "Overview",
    file: "/screens/overview.webp",
    text: "Pick a window from the list to jump to its workspace.",
    alt: "Moon Overview showing Code and Arc on two workspaces.",
  },
  {
    name: "Shortcuts",
    file: "/screens/shortcuts.webp",
    text: "Click the crescent in Moon’s bar to look up a shortcut.",
    alt: "Moon Shortcuts filtered to the focus commands and their Alt key combinations.",
  },
  {
    name: "Appearance",
    file: "/screens/appearance.webp",
    text: "Preview a theme or focus border colour before you save it.",
    alt: "Moon Appearance showing a live focus border preview and Light, Dark and System theme options.",
  },
];

export function InstallReference() {
  return (
    <>
      <ol className={styles.setup}>
        <li>
          Open <strong>Windows Settings → System → About</strong>. Match{" "}
          <strong>System type</strong> to the{" "}
          <a href="/download">x64 installer</a> or{" "}
          <a href="/download?arch=arm64">Arm64 installer</a>.
        </li>
        <li>
          Exit any other tiling window manager. Open the installer, approve the
          Windows prompt and choose <strong>Install</strong>. Setup installs Moon
          in Program Files.
        </li>
        <li>
          Choose <strong>Open Moon</strong> when setup finishes. Open two windows
          on the same workspace to try tiling.
        </li>
      </ol>
      <h3>Updates and other installers</h3>
      <ul className={styles.referenceList}>
        <li><a href={docs + "/installation.md#existing-installations"}>Update Moon</a></li>
        <li>
          <a href={docs + "/installation.md#per-user-installation"}>
            Install without administrator approval
          </a>
        </li>
        <li>
          Download the <a href="/download?format=zip">x64 ZIP</a> or{" "}
          <a href="/download?arch=arm64&format=zip">Arm64 ZIP</a>. Extract it
          before opening the installer.
        </li>
      </ul>
    </>
  );
}

export function ShortcutReference() {
  return (
    <>
      <p>
        These are Moon’s default Windows shortcuts. In the browser tour, you can
        also click each action, even if your browser reserves a shortcut.
      </p>
      <dl className={styles.shortcutList}>
        {shortcutRows.map(({ label, keys }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{keys.map((key) => <kbd key={key}>{key}</kbd>)}</dd>
          </div>
        ))}
      </dl>
      <details className={styles.stopMoon}>
        <summary>How do I stop Moon?</summary>
        <p>
          Choose <strong>Quit moon</strong> from the Moon tray menu to stop Moon
          and restore your windows. The emergency shortcut is{" "}
          <strong>Ctrl + Alt + Shift + F12</strong>.
        </p>
      </details>
    </>
  );
}

export function SettingsReference() {
  return (
    <>
      <p>Search for Moon in the Windows Start menu to reopen Settings.</p>
      <ul className={styles.settingsList}>
        {settingsScreens.map(({ name, file, text, alt }) => (
          <li key={name}>
            <a href={file} target="_blank" rel="noreferrer" aria-label={"Open " + name + " screenshot full size"}>
              <img src={file} width={1680} height={1140} loading="lazy" alt={alt} />
            </a>
            <div>
              <h3>{name}</h3>
              <p>{text}</p>
            </div>
          </li>
        ))}
      </ul>
      <a href={docs + "/config-reference.md"}>Configuration reference</a>
    </>
  );
}
