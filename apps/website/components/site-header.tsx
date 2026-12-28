"use client";

import { ArrowUpRight, Menu, X } from "lucide-react";
import { useRef } from "react";
import styles from "./site-header.module.css";

const links = [
  ["Features", "#features"],
  ["Playground", "#navigation"],
  ["Shortcuts", "#shortcuts"],
  ["Setup", "#quick-start"],
] as const;

function Links({ repository }: { repository: string }) {
  return (
    <>
      {links.map(([name, href]) => <a key={name} href={href}>{name}</a>)}
      <a href={repository} className={styles.source}>
        GitHub <ArrowUpRight size={15} aria-hidden="true" />
      </a>
    </>
  );
}

export default function SiteHeader({ repository }: { repository: string }) {
  const menu = useRef<HTMLElement>(null);
  return (
    <header className={styles.header}>
      <a className={styles.skip} href="#main">Skip to content</a>
      <div className={styles.bar}>
        <a className={styles.brand} href="#top" aria-label="Moon home">
          <img src="/icon.svg" alt="" width="38" height="38" />
          Moon
        </a>
        <nav aria-label="Main" className={styles.links}>
          <Links repository={repository} />
        </nav>
        <div className={styles.end}>
          <a className={styles.download} href="#download">Download</a>
          <button type="button" aria-label="Open navigation" className={styles.toggle} popoverTarget="menu">
            <Menu aria-hidden="true" />
          </button>
        </div>
        <nav
          ref={menu}
          popover="auto"
          id="menu"
          aria-label="Mobile"
          className={styles.menu}
          onClick={(event) => {
            if (event.target instanceof Element && event.target.closest("a")) {
              menu.current?.hidePopover();
            }
          }}
        >
          <button className={styles.close} type="button" popoverTarget="menu" popoverTargetAction="hide" aria-label="Close navigation">
            <X aria-hidden="true" size={19} />
          </button>
          <Links repository={repository} />
        </nav>
      </div>
    </header>
  );
}
