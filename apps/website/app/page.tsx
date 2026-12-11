import Image from "next/image";
import DesktopTour from "../components/desktop-tour";
import {
  InstallReference,
  SettingsReference,
  ShortcutReference,
} from "../components/reference-panels";
import lunar from "../public/lunar.webp";

export default function Home() {
  return (
    <DesktopTour
      wallpaper={
        <Image
          src={lunar}
          alt=""
          loading="eager"
          fetchPriority="high"
          sizes="(max-width: 700px) 100vw, 75vw"
        />
      }
      referencePanels={{
        "quick-start": <InstallReference />,
        shortcuts: <ShortcutReference />,
        settings: <SettingsReference />,
      }}
    />
  );
}
