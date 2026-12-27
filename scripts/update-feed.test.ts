import { afterAll, beforeAll, expect, test } from "bun:test";
import { createHash, generateKeyPairSync, verify } from "node:crypto";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { updateFeed } from "./update-feed";

const { privateKey, publicKey } = generateKeyPairSync("rsa", {
  modulusLength: 3072,
  publicKeyEncoding: { type: "spki", format: "pem" },
  privateKeyEncoding: { type: "pkcs8", format: "pem" },
});
const release = {
  version: "2026.12.06-0",
  sequence: 43,
  commit: "28b200f139a2333e3b1fac0d8733b927108cd8c2",
  dir: await mkdtemp(join(tmpdir(), "moon test feed ")),
};
const names = [
  "moon-2026.12.06-0-windows-x64-uiaccess.exe",
  "moon-2026.12.06-0-windows-x64-user-setup.exe",
  "moon-2026.12.06-0-windows-arm64-uiaccess.exe",
  "moon-2026.12.06-0-windows-arm64-user-setup.exe",
];

beforeAll(async () => {
  for (const name of [...names, "moon-windows-x64-setup.exe"])
    await writeFile(join(release.dir, name), name);
});
afterAll(() => rm(release.dir, { recursive: true, force: true }));

test("the exact signed bytes bind all four versioned installers", async () => {
  const feed = await updateFeed(
    release,
    publicKey,
    privateKey,
    new Date("2026-12-06T12:09:04.321Z"),
  );
  const envelope = JSON.parse(feed);
  expect(Object.keys(envelope)).toEqual(["payload", "signature"]);
  const payload = Buffer.from(envelope.payload, "base64");
  const signature = Buffer.from(envelope.signature, "base64");
  expect(signature.length).toBe(384);
  expect(verify("sha256", payload, publicKey, signature)).toBe(true);
  expect(JSON.parse(payload.toString())).toEqual({
    schema: 1,
    product: "Moon",
    channel: "stable",
    version: release.version,
    sequence: release.sequence,
    commit: release.commit,
    issued: "2026-12-06T12:09:04Z",
    expires: "2027-03-06T12:09:04Z",
    assets: names.map((name) => ({
      name,
      bytes: name.length,
      sha256: createHash("sha256").update(name).digest("hex"),
    })),
  });
  const changed = Buffer.from(payload.toString().replace("stable", "canary"));
  expect(verify("sha256", changed, publicKey, signature)).toBe(false);
});

test("reject missing or mismatched signing credentials", async () => {
  await expect(updateFeed(release, publicKey, "")).rejects.toThrow("PKCS#8");
  const other = generateKeyPairSync("rsa", { modulusLength: 3072 });
  const wrongKey = other.publicKey
    .export({ type: "spki", format: "pem" })
    .toString();
  await expect(updateFeed(release, wrongKey, privateKey)).rejects.toThrow(
    "does not match",
  );
});

test("reject incomplete, ambiguous or unsafe release identities", async () => {
  for (const input of [
    { sequence: 0 },
    { sequence: 1.1 },
    { sequence: 2147483648 },
    { version: "2027.02.29-1" },
    { version: "2027.01.01-65536" },
    { version: "2027.01.01-01" },
    { version: "../setup" },
    { commit: "28b200f" },
    { commit: "z".repeat(40) },
  ])
    await expect(
      updateFeed({ ...release, ...input }, publicKey, privateKey),
    ).rejects.toThrow("Invalid");
});

test("never sign a partial set of packages", async () => {
  const dir = await mkdtemp(join(release.dir, "partial-"));
  await expect(
    updateFeed({ ...release, dir }, publicKey, privateKey),
  ).rejects.toThrow("ENOENT");
  await writeFile(join(dir, names[0]!), "");
  await expect(
    updateFeed({ ...release, dir }, publicKey, privateKey),
  ).rejects.toThrow("Invalid installer");
});

test("the fixture CLI signs with a test key and refuses to overwrite a feed", async () => {
  const pem = join(release.dir, "fixture.pem");
  await writeFile(pem, publicKey);
  const publish = async () => {
    const child = Bun.spawn(
      [
        process.execPath,
        join(import.meta.dir, "update-feed.ts"),
        "--dir",
        release.dir,
        "--version",
        release.version,
        "--sequence",
        String(release.sequence),
        "--commit",
        release.commit,
        "--public-key",
        pem,
      ],
      {
        env: { ...Bun.env, MOON_UPDATE_SIGNING_KEY: privateKey },
        stderr: "pipe",
      },
    );
    return child.exited;
  };
  expect(await publish()).toBe(0);
  const file = join(release.dir, "moon-update-v1.json");
  const contents = await readFile(file, "utf8");
  const envelope = JSON.parse(contents);
  expect(
    verify(
      "sha256",
      Buffer.from(envelope.payload, "base64"),
      publicKey,
      Buffer.from(envelope.signature, "base64"),
    ),
  ).toBe(true);
  expect(await publish()).not.toBe(0);
  expect(await readFile(file, "utf8")).toBe(contents);
});
