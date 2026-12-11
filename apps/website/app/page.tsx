import {
  ArrowDown,
  ArrowDownToLine,
  ArrowUpRight,
  Keyboard,
  LayoutGrid,
  Palette,
  ScanSearch,
  Undo2,
} from "lucide-react";
import LunarPlate from "../components/lunar-plate";
import ScreenPreview from "../components/screen-preview";
import WorkspaceDemo from "../components/workspace-demo";

const repository = "https://github.com/hongymagic/moon";
const docs = `${repository}/blob/main/docs`;

function Wordmark() {
  return (
    <span className="wordmark">
      <img src="/icon.svg" alt="" width="36" height="36" />
      Moon
    </span>
  );
}

function DownloadLink({ architecture }: { architecture: "x64" | "Arm64" }) {
  const href = architecture === "Arm64" ? "/download?arch=arm64" : "/download";
  return (
    <a className="download-button" href={href}>
      <ArrowDownToLine size={18} aria-hidden="true" />
      Download {architecture}
    </a>
  );
}

const screens = [
  {
    name: "Overview",
    file: "/screens/overview.webp",
    icon: LayoutGrid,
    description: "Pick a window from the list to jump to its workspace.",
    alt: "Moon Overview showing Code and Arc on workspace 1 and another Code window on workspace 2.",
  },
  {
    name: "Shortcuts",
    file: "/screens/shortcuts.webp",
    icon: Keyboard,
    description:
      "Click the crescent at the top of your screen to look up a shortcut.",
    alt: "Moon Shortcuts filtered to focus commands, showing their Alt key combinations.",
  },
  {
    name: "Appearance",
    file: "/screens/appearance.webp",
    icon: Palette,
    description:
      "Choose a theme or try a different border colour. Click Save changes when the preview looks right.",
    alt: "Moon Appearance with a live border preview and Light, Dark, and System theme options.",
  },
];

export default function Home() {
  return (
    <>
      <a className="skip-link" href="#main">
        Skip to content
      </a>
      <header className="masthead" id="top">
        <div className="wrap nav-inner">
          <a className="home-link" href="#top" aria-label="Moon home">
            <Wordmark />
          </a>
          <nav aria-label="Primary navigation">
            <a href="#quick-start">Quick start</a>
            <a href="#navigation">Navigation</a>
            <a href="#settings">Settings</a>
            <a className="repo-link" href={repository}>
              GitHub <ArrowUpRight size={15} aria-hidden="true" />
            </a>
          </nav>
        </div>
      </header>
      <main id="main">
        <section className="hero" aria-labelledby="hero-title" data-enter>
          <div className="wrap hero-inner">
            <div className="hero-copy">
              <p className="hero-license">Free and open source</p>
              <h1 id="hero-title">
                Window tiling <br />
                <em>
                  for <span className="platform-name">Windows 11</span>
                </em>
              </h1>
              <p className="hero-lead">
                Moon puts your editor and browser side by side as you open them.
                Hold Alt and tap the left or right arrow to switch between the
                two.
              </p>
              <div className="hero-actions">
                <div className="installer-links">
                  <DownloadLink architecture="x64" />
                  <DownloadLink architecture="Arm64" />
                </div>
                <p className="installer-note">
                  Match the installer to <strong>System type</strong> in{" "}
                  <strong>Windows Settings → System → About</strong>.
                </p>
                <a className="hero-guide" href="#navigation">
                  Try the tiling demo <ArrowDown size={16} aria-hidden="true" />
                </a>
              </div>
            </div>
            <LunarPlate />
          </div>
        </section>

        <section
          id="quick-start"
          className="quick-section"
          aria-labelledby="quick-title"
        >
          <div className="wrap">
            <h2 id="quick-title">Install Moon</h2>
            <div className="quick-grid">
              <ol className="setup-steps">
                <li>
                  <p>
                    Check <strong>System type</strong> in{" "}
                    <strong>Windows Settings → System → About</strong> and
                    download the matching <a href="/download">x64 installer</a>{" "}
                    or <a href="/download?arch=arm64">Arm64 installer</a>.
                  </p>
                </li>
                <li>
                  <p>
                    Exit any other tiling window manager. Open the installer,
                    approve the Windows prompt and choose{" "}
                    <strong>Install</strong>. Setup installs Moon in Program Files.
                  </p>
                </li>
                <li>
                  <p>
                    Choose <strong>Open Moon</strong> when setup finishes.
                    Open two windows on the same workspace to try tiling.
                  </p>
                </li>
              </ol>
              <aside
                className="setup-options"
                aria-labelledby="setup-options-title"
              >
                <h3 id="setup-options-title">Updates and other installers</h3>
                <a href={`${docs}/installation.md#existing-installations`}>
                  Update Moon
                </a>
                <a href={`${docs}/installation.md#per-user-installation`}>
                  Install without administrator approval
                </a>
                <p>
                  The standard installer also comes as an{" "}
                  <a href="/download?format=zip">x64 ZIP</a> or{" "}
                  <a href="/download?arch=arm64&format=zip">Arm64 ZIP</a>.
                  Extract the ZIP before opening the installer.
                </p>
              </aside>
            </div>
          </div>
        </section>

        <section
          id="navigation"
          className="navigation-section"
          aria-labelledby="navigation-title"
        >
          <div className="wrap nav-grid">
            <div className="navigation-copy">
              <p className="eyebrow">
                <Keyboard size={15} /> Navigation
              </p>
              <h2 id="navigation-title">Getting around</h2>
              <p className="section-lead">
                The orange border shows which window gets your keystrokes. Use
                the demo buttons to focus or move a window, or switch workspaces.
              </p>
              <div className="shortcut-notes">
                <div>
                  <span>
                    <ScanSearch size={16} /> Find a window
                  </span>
                  <span>
                    <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Space</kbd>
                  </span>
                </div>
                <div>
                  <span>
                    <Undo2 size={16} /> Undo a layout change
                  </span>
                  <span>
                    <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>Z</kbd>
                  </span>
                </div>
              </div>
              <details className="exit-note">
                <summary>How do I stop Moon?</summary>
                <p>
                  Choose <strong>Quit moon</strong> from the Moon tray menu to
                  stop Moon and restore your windows. The default emergency
                  shortcut is <strong>Ctrl + Alt + Shift + F12</strong>.
                </p>
              </details>
            </div>
            <WorkspaceDemo />
          </div>
        </section>

        <section
          id="settings"
          className="settings-section"
          aria-labelledby="settings-title"
        >
          <div className="wrap">
            <div className="settings-heading">
              <div>
                <h2 id="settings-title">Moon Settings</h2>
                <p className="settings-intro">
                  Search for Moon in Start to reopen Settings.
                </p>
              </div>
              <a className="text-link" href={`${docs}/config-reference.md`}>
                Configuration reference <ArrowUpRight size={16} />
              </a>
            </div>
            <div className="screen-gallery">
              {screens.map(({ icon: Icon, ...screen }) => (
                <article className="screen-card" key={screen.name}>
                  <div className={`gallery-stage ${screen.name.toLowerCase()}`}>
                    <ScreenPreview
                      name={screen.name}
                      file={screen.file}
                      alt={screen.alt}
                      width={1680}
                      height={1140}
                    />
                  </div>
                  <h3>
                    <Icon size={19} />
                    {screen.name}
                  </h3>
                  <p>{screen.description}</p>
                </article>
              ))}
            </div>
          </div>
        </section>
      </main>
      <footer>
        <div className="wrap footer-inner">
          <a className="home-link" href="#top" aria-label="Moon, back to top">
            <Wordmark />
          </a>
          <div className="footer-links">
            <a href={`${repository}/releases/latest`}>
              Releases <ArrowUpRight size={13} />
            </a>
            <a href={`${repository}/blob/main/LICENSE`}>
              MIT license <ArrowUpRight size={13} />
            </a>
            <a href={repository}>
              GitHub <ArrowUpRight size={13} />
            </a>
          </div>
          <a
            className="image-credit"
            href="https://science.nasa.gov/photojournal/nearside-spectacular/"
          >
            Lunar image · NASA/GSFC/ASU
          </a>
        </div>
      </footer>
    </>
  );
}
