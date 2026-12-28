import { Braces, Check, FileText, ImageIcon, Pin, SquareTerminal } from "lucide-react";
import type { ReactNode } from "react";
import styles from "./sample-apps.module.css";

const apps = {
  photo: { name: "Eclipse", icon: ImageIcon },
  notes: { name: "Field notes", icon: FileText },
  code: { name: "config.toml", icon: Braces },
  terminal: { name: "Terminal", icon: SquareTerminal },
} as const;

export type AppName = keyof typeof apps;

export function appName(app: AppName) {
  return apps[app].name;
}

export function WindowTitle({ app, pinned }: { app: AppName; pinned?: boolean }) {
  const { icon: Icon, name } = apps[app];
  return (
    <span className={styles.title}>
      <Icon aria-hidden="true" />
      {name}
      {pinned && <Pin aria-hidden="true" fill="currentColor" />}
      <span className={styles.chrome} aria-hidden="true">
        − □ ×
      </span>
    </span>
  );
}

function Code({ children }: { children: ReactNode }) {
  return <pre className={styles.code}>{children}</pre>;
}

export function WindowContent({ app }: { app: AppName }) {
  return (
    <div className={styles.content} data-app={app}>
      {app === "photo" && (
        <img
          src="/eclipse.webp"
          width={1024}
          height={1024}
          alt="A solar eclipse over sunlit orange mountain ridges"
          loading="lazy"
          draggable="false"
        />
      )}
      {app === "notes" && (
        <div className={styles.note}>
          <span>FIELD NOTES / 01</span>
          <strong>Chasing the eclipse</strong>
          <p>Set up on the west ridge. Leave room for the peaks below the sun.</p>
          <div>
            <Check /> Scout the trail
          </div>
          <div>
            <Check /> Pack the tripod
          </div>
          <div>Print the photos</div>
        </div>
      )}
      {app === "code" && (
        <Code>
          <span># My desktop</span>
          {"\n"}
          theme = <em>"dark"</em>
          {"\n"}
          tile-drag = <b>true</b>
          {"\n"}
          workspace-animation = <b>true</b>
          {"\n\n"}
          <strong>[gaps]</strong>
          {"\n"}
          inner = <b>24</b>
          {"\n"}
          outer = <b>32</b>
          {"\n\n"}
          <strong>[borders]</strong>
          {"\n"}
          width = <b>4</b>
          {"\n"}
          focused = <em>"terracotta"</em>
        </Code>
      )}
      {app === "terminal" && (
        <Code>
          <strong>❯</strong> moon config validate{"\n"}
          <em>Configuration is valid</em>
          {"\n\n"}
          <strong>❯</strong> moon workspace 2{"\n"}
          <strong>❯</strong> <b>▍</b>
        </Code>
      )}
    </div>
  );
}
