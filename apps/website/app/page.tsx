import Hero from "../components/hero";
import DesktopTour from "../components/desktop-tour";
import FeatureStory from "../components/feature-story";
import SiteHeader from "../components/site-header";
import { siteMetadata } from "./site-metadata";
import {
  Footer,
  InstallReference,
  repository,
  SettingsReference,
  ShortcutReference,
  Updates,
} from "../components/reference-panels";

export const metadata = siteMetadata({
  path: "/",
  title: "Moon | Tiling window manager for Windows 11",
  description:
    "Moon tiles your windows, reopens workspace apps and remembers your layouts. Try the interactive demo or download Moon for Windows 11.",
  image: "/share.jpg",
  alt: "Windows, in orbit. Moon is a free, open-source tiling window manager for Windows 11.",
});

export default function Home() {
  return (
    <div id="top">
      <SiteHeader repository={repository} />
      <main tabIndex={-1} id="main">
        <Hero />
        <FeatureStory />
        <DesktopTour />
        <ShortcutReference />
        <SettingsReference />
        <Updates />
        <InstallReference />
      </main>
      <Footer />
    </div>
  );
}
