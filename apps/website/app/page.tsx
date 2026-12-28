import Hero from "../components/hero";
import DesktopTour from "../components/desktop-tour";
import FeatureStory from "../components/feature-story";
import SiteHeader from "../components/site-header";
import {
  Footer,
  InstallReference,
  repository,
  SettingsReference,
  ShortcutReference,
  Updates,
} from "../components/reference-panels";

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
