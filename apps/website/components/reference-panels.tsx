import {
  ArrowDown,
  ArrowDownToLine,
  ArrowRight,
  ArrowUp,
  ArrowUpRight,
  Keyboard,
  RefreshCw,
} from "lucide-react";
import Link from "next/link";
import SettingsGallery from "./settings-gallery";
import styles from "./reference-panels.module.css";

export const repository = "https://github.com/hongymagic/moon";
const docs = repository + "/blob/main/docs";

const shortcuts = [
  ["Focus a neighboring window", "Alt", "← ↑ ↓ →"],
  ["Move the focused window", "Alt", "Shift", "← ↑ ↓ →"],
  ["Switch workspace", "Alt", "1–9, 0"],
  ["Move to a workspace and follow", "Alt", "Shift", "1–9, 0"],
  ["Toggle floating", "Alt", "Shift", "Space"],
  ["Open Overview", "Ctrl", "Alt", "Space"],
  ["Undo a layout change", "Ctrl", "Alt", "Z"],
] as const;

export function ShortcutReference() {
  return (
    <section className={styles.keys} aria-labelledby="shortcuts-title" id="shortcuts">
      <div className={styles.split}>
        <div className={styles.keyIntro}>
          <Keyboard size={32} strokeWidth={1.5} aria-hidden="true" />
          <h2 id="shortcuts-title">Keyboard shortcuts.</h2>
          <p>
            Prefer H, J, K and L? They work just like the left, down, up and right arrows. Click the
            crescent in Moon’s bar to see your shortcuts.
          </p>
          <a href="#settings">
            Explore Settings <ArrowDown size={16} aria-hidden="true" />
          </a>
        </div>
        <dl className={styles.shortcutList}>
          {shortcuts.map(([label, ...keys]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>
                {keys.map((key) => (
                  <kbd key={key}>{key}</kbd>
                ))}
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </section>
  );
}

export function SettingsReference() {
  return (
    <section className={styles.settings} aria-labelledby="settings-title" id="settings">
      <div className={styles.settingsInner}>
        <div className={styles.settingsHeading}>
          <h2 id="settings-title">Moon Settings.</h2>
          <a href={docs + "/config-reference.md"}>
            Configuration reference <ArrowUpRight size={17} aria-hidden="true" />
          </a>
        </div>
        <SettingsGallery />
      </div>
    </section>
  );
}

export function Updates() {
  return (
    <section aria-labelledby="updates-title" className={styles.updates} id="updates">
      <div className={styles.globe} aria-hidden="true">
        <img src="/lunar.webp" width="1152" height="1152" alt="" loading="lazy" />
      </div>
      <div className={styles.copy}>
        <div className="eyebrow">
          <RefreshCw size={17} aria-hidden="true" /> Automatic updates
        </div>
        <h2 id="updates-title">
          New version.
          <br />
          <span>Same desktop.</span>
        </h2>
        <p>
          Leave Moon running. It installs verified updates in a quiet moment and keeps your
          workspaces, window positions and focus intact. Even an unsaved Settings draft can stay
          open.
        </p>
        <Link href="/updates">
          How updates work <ArrowRight size={16} aria-hidden="true" />
        </Link>
      </div>
    </section>
  );
}

export function InstallReference() {
  return (
    <section id="download" className={styles.download} aria-labelledby="download-title">
      <div id="quick-start" className={styles.setup}>
        <img src="/icon.svg" width="68" height="68" alt="" />
        <h2 id="download-title">Get Moon for Windows 11.</h2>
        <p>
          Check <strong>Settings → System → About → System type</strong> in Windows and choose the
          matching installer.
        </p>
        <div className={styles.downloads}>
          <a href="/download" className="pill">
            <ArrowDownToLine aria-hidden="true" size={18} /> Download x64
          </a>
          <a href="/download?arch=arm64" className="pill">
            <ArrowDownToLine aria-hidden="true" size={18} /> Download Arm64
          </a>
        </div>
        <div className={styles.alternates}>
          <a href="/download?format=zip">x64 ZIP</a>
          <a href="/download?arch=arm64&format=zip">Arm64 ZIP</a>
          <a href={docs + "/installation.md#per-user-installation"}>
            Install without admin access <ArrowUpRight size={14} aria-hidden="true" />
          </a>
        </div>

        <div className={styles.faq}>
          <details>
            <summary>How do I get started?</summary>
            <ol>
              <li>
                Exit any other tiling window manager. If you downloaded the ZIP, extract it first.
              </li>
              <li>
                Open the installer, approve the Windows prompt and select <strong>Install</strong>.
                Setup puts Moon in Program Files.
              </li>
              <li>
                Choose <strong>Open Moon</strong>. Open two windows on the same workspace to try
                tiling.
              </li>
            </ol>
            <p>
              To launch Moon at sign-in, open Moon Settings from Start and enable it under{" "}
              <strong>General</strong>.
            </p>
            <a href={docs + "/installation.md"}>
              Read the installation guide <ArrowUpRight size={16} aria-hidden="true" />
            </a>
          </details>
          <details>
            <summary>How do I update an older installation?</summary>
            <p>
              Current versions update automatically. If your version predates automatic updates,
              choose <strong>Exit</strong> in the Moon tray menu, close Moon Settings, then install
              the same edition once using the original Windows account.
            </p>
            <a href={docs + "/installation.md#existing-installations"}>
              Upgrade instructions <ArrowUpRight size={16} aria-hidden="true" />
            </a>
          </details>
          <details>
            <summary>How do I stop Moon and restore my windows?</summary>
            <p>
              Choose <strong>Exit</strong> from the Moon tray menu to restore your original window
              positions. You can also use the emergency shortcut{" "}
              <strong>Ctrl + Alt + Shift + F12</strong>.
            </p>
          </details>
        </div>
      </div>
    </section>
  );
}

export function Footer() {
  return (
    <footer className={styles.footer}>
      <div>
        <a href={repository}>GitHub</a>
        <a href={repository + "/releases/latest"}>Releases</a>
        <a href={repository + "/blob/main/LICENSE"}>MIT license</a>
        <a href="/notices.txt">Notices</a>
        <a href="https://science.nasa.gov/photojournal/nearside-spectacular/">
          Lunar mosaic · NASA/GSFC/ASU
        </a>
      </div>
      <a href="#top" aria-label="Back to top">
        <ArrowUp size={20} aria-hidden="true" />
      </a>
    </footer>
  );
}
