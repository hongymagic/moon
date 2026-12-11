import { Braces, FileText, Folder, Image as ImageFile, ListChecks } from "lucide-react";
import type { Tile, Workspace, WorkspaceNumber } from "./desktop-state";
import styles from "./desktop-tour.module.css";

const windowFiles = {
  config: { name: "moon.toml", icon: Braces },
  notes: { name: "Field notes", icon: FileText },
  photo: { name: "Lunar surface", icon: ImageFile },
  plan: { name: "Capture plan", icon: FileText },
  files: { name: "Pictures", icon: Folder },
  checklist: { name: "Checklist", icon: ListChecks },
};

type WindowFile = keyof typeof windowFiles;

export const scenes = {
  1: { name: "Tiling", files: ["config", "notes"] },
  2: { name: "Focus", files: ["photo", "notes"] },
  3: { name: "Move", files: ["plan", "files"] },
  4: { name: "Floating", files: ["photo", "checklist"] },
} as const satisfies Record<WorkspaceNumber, { name: string; files: [WindowFile, WindowFile] }>;

export function windowName(workspace: WorkspaceNumber, tile: Tile) {
  return windowFiles[scenes[workspace].files[tile]].name;
}

const configLines = [
  { text: 'theme = "dark"' },
  { text: "workspace-animation = true" },
  { text: "" },
  { text: "[gaps]", section: true },
  { text: "inner = 24" },
  { text: "outer = 32" },
  { text: "" },
  { text: "[borders]", section: true },
  { text: "width = 4" },
  { text: 'focused = "terracotta"' },
];

function WindowContents({ file }: { file: WindowFile }) {
  switch (file) {
    case "config":
      return (
        <div className={styles.editor}>
          <code>
            {configLines.map(({ text, section }, index) => (
              <span className={styles.codeLine} key={index}>
                <span aria-hidden="true">{index + 1}</span>
                <span data-section={section || undefined}>{text}</span>
              </span>
            ))}
          </code>
        </div>
      );
    case "notes":
      return (
        <div className={styles.paper}>
          <strong>Field notes</strong>
          <p>Look for the shadows along the crater rim.</p>
          <p>Keep the lunar image open beside this note.</p>
        </div>
      );
    case "photo":
      return (
        <div className={styles.photo}>
          <img
            src="/lunar.webp"
            width={1152}
            height={1152}
            loading="lazy"
            alt="A near-side image of the Moon with a bright rim and a cratered surface."
          />
        </div>
      );
    case "plan":
      return (
        <div className={styles.paper}>
          <strong>Capture plan</strong>
          <ol>
            <li>Find the crater rim.</li>
            <li>Compare the two edges.</li>
            <li>Save a crop for the notes.</li>
          </ol>
        </div>
      );
    case "files":
      return (
        <ul className={styles.fileList}>
          <li><ImageFile size={17} aria-hidden="true" /> Lunar surface.webp</li>
          <li><FileText size={17} aria-hidden="true" /> Field notes.txt</li>
        </ul>
      );
    case "checklist":
      return (
        <div className={styles.paper}>
          <strong>Checklist</strong>
          <ul>
            <li>Compare the bright and dark edges.</li>
            <li>Write down where the shadow starts.</li>
          </ul>
        </div>
      );
  }
}

export function DesktopWindows({
  workspace,
  space,
  onSelect,
}: {
  workspace: WorkspaceNumber;
  space: Workspace;
  onSelect: (tile: Tile) => void;
}) {
  const split = space.secondOpen && !space.floating.some(Boolean);

  return (
    <div className={styles.windows}>
      <div className={styles.workspaceLabel}>
        <span>Workspace {workspace}</span>
        <span>{scenes[workspace].name}</span>
        <span className={styles.mobileFocus}>{windowName(workspace, space.focused)} focused</span>
      </div>
      <div className={styles.tiles} data-split={split}>
        {([0, 1] as const).map((tile) => {
          const file = scenes[workspace].files[tile];
          const { name, icon: Icon } = windowFiles[file];
          const closed = tile === 1 && !space.secondOpen;
          const focused = tile === space.focused;
          return (
            <article
              key={tile}
              className={styles.tile}
              inert={closed}
              data-tile={tile}
              data-side={(tile === 1) !== space.swapped ? "right" : "left"}
              data-floating={space.floating[tile]}
              data-focused={focused}
              data-closed={closed}
            >
              <button
                type="button"
                className={styles.titlebar}
                aria-pressed={focused}
                onClick={() => onSelect(tile)}
              >
                <Icon size={17} aria-hidden="true" />
                <span>{name}</span>
                {focused && <span className={styles.activeMark} aria-hidden="true">Focused</span>}
              </button>
              <WindowContents file={file} />
            </article>
          );
        })}
      </div>
    </div>
  );
}
