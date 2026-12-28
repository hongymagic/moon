import Image from "next/image";
import { ArrowDown, Play } from "lucide-react";
import moon from "../public/moonrise.webp";
import styles from "./hero.module.css";

function Orbit() {
  return (
    <svg className={styles.orbit} viewBox="0 0 1000 1000" fill="none">
      <defs>
        <linearGradient id="orbit-light" x1="0" y1="0" x2="1" y2="0">
          <stop stopColor="#fff0d9" stopOpacity=".8" />
          <stop offset=".46" stopColor="#ffcca1" stopOpacity=".24" />
          <stop offset="1" stopColor="#ffccac" stopOpacity=".78" />
        </linearGradient>
      </defs>
      <g transform="translate(500 500) rotate(-28)">
        <path
          d="M -458 -97 A 638 139 0 1 0 458 -97"
          stroke="url(#orbit-light)"
          vectorEffect="non-scaling-stroke"
        />
        <circle cx="462" cy="96" r="5" fill="#fff4da" className={styles.satellite} />
      </g>
    </svg>
  );
}

export default function Hero() {
  return (
    <section className={styles.hero} aria-labelledby="headline">
      <div className={styles.sky} aria-hidden="true">
        <div className={styles.stars} />
        <div className={styles.orb}>
          <Image
            className={styles.moon}
            src={moon}
            alt=""
            loading="eager"
            fetchPriority="high"
            unoptimized
          />
          <div className={styles.shadow} />
          <Orbit />
        </div>
        <div className={styles.horizon} />
      </div>

      <div className={styles.intro}>
        <h1 id="headline">
          Windows,
          <br />
          <span>in orbit.</span>
        </h1>
        <p>Moon is a free, open-source tiling window manager for Windows 11.</p>
        <div className={styles.actions}>
          <a href="#download" className={"pill " + styles.primary}>
            <svg aria-hidden="true" width="18" height="18" viewBox="0 0 18 18" fill="currentColor">
              <path d="M0 0h8.4v8.4H0zM9.6 0H18v8.4H9.6zM0 9.6h8.4V18H0zm9.6 0H18V18H9.6z" />
            </svg>
            Download for Windows
          </a>
          <a href="#navigation" className={styles.try}>
            <span>
              <Play size={13} strokeWidth={1.6} fill="currentColor" aria-hidden="true" />
            </span>
            Try the demo
          </a>
        </div>
      </div>
      <a href="#features" className={styles.scroll}>
        <ArrowDown size={18} aria-hidden="true" /> Scroll to explore
      </a>
    </section>
  );
}
