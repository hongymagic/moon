import {
  constants,
  createPrivateKey,
  createPublicKey,
  sign,
  verify,
} from "node:crypto";
import { lstat, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { parseArgs } from "node:util";

interface Release {
  dir: string;
  version: string;
  sequence: number;
  commit: string;
}

const lifetime = 90 * 24 * 60 * 60 * 1000;
const maxInstallerBytes = 128 * 1024 * 1024;

function utc(date: Date) {
  return date.toISOString().replace(/\.\d{3}Z$/, "Z");
}

function validate({ version, sequence, commit }: Release) {
  const tag = /^([1-9]\d{3}\.\d{2}\.\d{2})-(0|[1-9]\d{0,4})$/.exec(version);
  if (!tag || Number(tag[2]) > 65535) throw new Error("Invalid release tag");
  const day = tag[1]!.replaceAll(".", "-") + "T00:00:00Z";
  const date = new Date(day);
  if (!Number.isFinite(date.valueOf()) || utc(date) !== day)
    throw new Error("Invalid release date");
  if (!Number.isInteger(sequence) || sequence < 1 || sequence > 2_147_483_647)
    throw new Error("Invalid update sequence");
  if (!/^[a-f0-9]{40}$/.test(commit)) throw new Error("Invalid release commit");
}

async function installer(dir: string, name: string) {
  const path = join(dir, name);
  const file = await lstat(path);
  if (!file.isFile() || file.size < 1 || file.size > maxInstallerBytes)
    throw new Error("Invalid installer " + name);
  const data = await readFile(path);
  if (data.length !== file.size) throw new Error("Installer size changed");
  return {
    name,
    bytes: data.length,
    sha256: new Bun.CryptoHasher("sha256").update(data).digest("hex"),
  };
}

// Sign the exact UTF-8 bytes consumed by MoonUpdate. The outer JSON is only
// framing. No canonicalization or JSON reconstruction is needed on Windows.
export async function updateFeed(
  release: Release,
  publicPem: string,
  privatePem: string,
  now = new Date(),
) {
  validate(release);
  if (!privatePem.startsWith("-----BEGIN PRIVATE KEY-----"))
    throw new Error("Missing or invalid PKCS#8 update signing key");
  if (!publicPem.startsWith("-----BEGIN PUBLIC KEY-----"))
    throw new Error("Missing or invalid SPKI update verification key");
  const publicKey = createPublicKey(publicPem);
  const privateKey = createPrivateKey(privatePem);
  for (const key of [publicKey, privateKey]) {
    if (
      key.asymmetricKeyType !== "rsa" ||
      key.asymmetricKeyDetails?.modulusLength !== 3072 ||
      key.asymmetricKeyDetails.publicExponent !== 65537n
    )
      throw new Error("Expected RSA-3072 update key with exponent 65537");
  }

  const { dir, version, sequence, commit } = release;
  const assets = [];
  for (const arch of ["x64", "arm64"]) {
    for (const edition of ["uiaccess", "user-setup"]) {
      const name = `moon-${version}-windows-${arch}-${edition}.exe`;
      assets.push(await installer(dir, name));
    }
  }
  const payload = Buffer.from(
    JSON.stringify({
      schema: 1,
      product: "Moon",
      channel: "stable",
      version,
      sequence,
      commit,
      issued: utc(now),
      expires: utc(new Date(now.valueOf() + lifetime)),
      assets,
    }),
  );
  const padding = constants.RSA_PKCS1_PADDING;
  const signature = sign("sha256", payload, { key: privateKey, padding });
  if (!verify("sha256", payload, { key: publicKey, padding }, signature))
    throw new Error(
      "Signing key does not match the installed verification key",
    );
  return JSON.stringify({
    payload: payload.toString("base64"),
    signature: signature.toString("base64"),
  });
}

if (import.meta.main) {
  const { values } = parseArgs({
    args: Bun.argv.slice(2),
    options: {
      dir: { type: "string" },
      version: { type: "string" },
      sequence: { type: "string" },
      commit: { type: "string" },
      "public-key": { type: "string" },
    },
  });
  const { dir, version, commit, sequence } = values;
  if (!dir || !version || !commit || !sequence || !/^[1-9]\d*$/.test(sequence))
    throw new Error("Expected --dir --version --commit --sequence");
  const publicKey =
    values["public-key"] ?? join(import.meta.dir, "update-public.pem");
  const feed = await updateFeed(
    { dir, version, commit, sequence: Number(sequence) },
    await readFile(publicKey, "utf8"),
    process.env.MOON_UPDATE_SIGNING_KEY ?? "",
  );
  await writeFile(join(dir, "moon-update-v1.json"), feed, { flag: "wx" });
}
