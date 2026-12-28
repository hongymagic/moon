"use client";

import { ArrowUpRight, Menu, X } from "lucide-react";
import styles from "./site-header.module.css";

const homeLinks = [
  ["Features", "#features"],
  ["Playground", "#navigation"],
  ["Shortcuts", "#shortcuts"],
  ["Settings", "#settings"],
] as const;

const updateLinks = [
  ["Update demo", "#walkthrough"],
  ["Recovery", "#recovery"],
  ["Questions", "#questions"],
] as const;

type HeaderProps = { repository: string; page?: "home" | "updates" };

function Links({ repository, page }: HeaderProps) {
  const links = page === "updates" ? updateLinks : homeLinks;
  return (
    <>
      {links.map(([name, href]) => (
        <a key={name} href={href}>
          {name}
        </a>
      ))}
      <a href={repository} className={styles.source}>
        GitHub <ArrowUpRight size={15} aria-hidden="true" />
      </a>
    </>
  );
}

export default function SiteHeader({ repository, page = "home" }: HeaderProps) {
  return (
    <header className={styles.header}>
      <a className={styles.skip} href="#main">
        Skip to content
      </a>
      <div className={styles.bar}>
        <a className={styles.brand} href={page === "home" ? "#top" : "/"} aria-label="Moon home">
          <span className={styles.phase} aria-hidden="true" />
          Moon
        </a>
        <nav aria-label="Main" className={styles.links}>
          <Links repository={repository} page={page} />
        </nav>
        <div className={styles.end}>
          <a className={styles.download} href={page === "home" ? "#download" : "/#download"}>
            Download
          </a>
          <button
            type="button"
            aria-label="Open navigation"
            className={styles.toggle}
            popoverTarget="menu"
          >
            <Menu aria-hidden="true" />
          </button>
        </div>
        <nav
          popover="auto"
          id="menu"
          aria-label="Mobile"
          className={styles.menu}
          onClick={(event) => {
            if (event.target instanceof Element && event.target.closest("a")) {
              event.currentTarget.hidePopover();
            }
          }}
        >
          <button
            className={styles.close}
            type="button"
            popoverTarget="menu"
            popoverTargetAction="hide"
            aria-label="Close navigation"
          >
            <X aria-hidden="true" size={19} />
          </button>
          <Links repository={repository} page={page} />
        </nav>
      </div>
    </header>
  );
}
