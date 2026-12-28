import type { Metadata, Viewport } from "next";
import { GeistSans } from "geist/font/sans";
import { GeistMono } from "geist/font/mono";
import "./globals.css";

const title = "Moon | Tiling window manager for Windows 11";
const description =
  "Moon tiles your windows, reopens workspace apps and remembers your layouts. Try the interactive demo or download Moon for Windows 11.";
const preview = {
  url: "/share.jpg",
  width: 1200,
  height: 630,
  alt: "Windows, in orbit. Moon is a free, open-source tiling window manager for Windows 11.",
};

export const metadata: Metadata = {
  metadataBase: new URL("https://moon.hongy.dev"),
  title,
  description,
  alternates: { canonical: "/" },
  openGraph: {
    title,
    description,
    url: "/",
    type: "website",
    siteName: "Moon",
    images: [preview],
  },
  twitter: {
    card: "summary_large_image",
    title,
    description,
    images: [preview],
  },
  other: { "site-kind": "software", "page-type": "software" },
};

export const viewport: Viewport = { themeColor: "#070708" };

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="en" data-type="software" className={`${GeistSans.variable} ${GeistMono.variable}`}>
      <body>{children}</body>
    </html>
  );
}
