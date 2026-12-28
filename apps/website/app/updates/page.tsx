import { ArrowLeft, ArrowUpRight } from "lucide-react";
import Link from "next/link";
import { Footer, repository } from "../../components/reference-panels";
import SiteHeader from "../../components/site-header";
import reference from "../../components/reference-panels.module.css";
import { siteMetadata } from "../site-metadata";
import Recovery from "./recovery";
import UpdateDemo from "./update-demo";
import styles from "./page.module.css";

export const metadata = siteMetadata({
  path: "/updates",
  title: "How automatic updates work | Moon",
  description:
    "Try an update on a sample desktop. See how Moon verifies downloads, waits for a quiet moment and keeps your windows in place.",
  image: "/share-updates.jpg",
  alt: "Moon updates. You keep working. The Photo workspace with Eclipse and Field notes, side by side.",
});

const guide = repository + "/blob/main/docs/automatic-updates.md";

export default function UpdatesPage() {
  return (
    <div id="top">
      <SiteHeader repository={repository} page="updates" />
      <main id="main" tabIndex={-1}>
        <UpdateDemo />
        <Recovery />
        <section className={styles.questions} id="questions" aria-labelledby="questions-title">
          <div>
            <h2 id="questions-title">Update questions.</h2>
            <a href={guide}>
              Read the technical guide <ArrowUpRight size={16} aria-hidden="true" />
            </a>
          </div>
          <div className={reference.faq}>
            <details>
              <summary>Do I need to turn updates on?</summary>
              <p>
                Both the standard and per-user installers set up automatic updates. You can leave
                Moon running. Updates work even if you’ve turned off launch at sign-in.
              </p>
              <p>
                If your copy predates automatic updates, upgrade once with the installer for the
                same edition.
              </p>
              <a href={repository + "/blob/main/docs/installation.md#existing-installations"}>
                Upgrade instructions <ArrowUpRight size={15} aria-hidden="true" />
              </a>
            </details>
            <details>
              <summary>How often does Moon check?</summary>
              <p>
                Windows runs a local task every 15 minutes. It usually checks GitHub about 15
                minutes after setup and roughly every six hours after that. The task can catch up
                after sleep.
              </p>
            </details>
            <details>
              <summary>What leaves my PC?</summary>
              <p>
                Moon requests the release information and installer from GitHub. Your configuration,
                window details and update health reports stay on your PC.
              </p>
            </details>
            <details>
              <summary>What happens to my Settings window?</summary>
              <p>
                An open Settings window keeps running with your draft intact. The next Settings
                window you open uses the new version.
              </p>
            </details>
            <details>
              <summary>How can I check my running version?</summary>
              <p>
                Run <code>moon query stats</code> in a terminal and look for <code>version</code>.
                During a handoff, <code>moon --version</code> can already show the newer version on
                disk.
              </p>
              <a href={guide + "#inspect-a-client"}>
                Inspect update status <ArrowUpRight size={15} aria-hidden="true" />
              </a>
            </details>
            <details>
              <summary>Can I still restore my original window positions?</summary>
              <p>
                Yes. The new version keeps the original positions Moon saved. Choose{" "}
                <strong>Exit</strong> in the tray menu to restore them.
              </p>
            </details>
          </div>
        </section>
        <div className={styles.return}>
          <Link href="/#updates">
            <ArrowLeft size={17} aria-hidden="true" /> Back to Moon
          </Link>
        </div>
      </main>
      <Footer />
    </div>
  );
}
