import type { Metadata } from "next";

type PageInfo = {
  title: string;
  description: string;
  path: string;
  image: string;
  alt: string;
};

export function siteMetadata({ title, description, path, image, alt }: PageInfo): Metadata {
  const images = [{ url: image, width: 1200, height: 630, alt }];
  return {
    title,
    description,
    alternates: { canonical: path },
    openGraph: { title, description, url: path, type: "website", siteName: "Moon", images },
    twitter: { card: "summary_large_image", title, description, images },
  };
}
