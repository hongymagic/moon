import { test, expect, type Page } from "@playwright/test";
import { readFile } from "node:fs/promises";
import defaults from "./fixtures/defaults.json" with { type: "json" };

type Message = {
  id: number;
  method: string;
  params: {
    expected_source?: string | null;
    edits?: unknown[];
    [key: string]: unknown;
  };
};
type Host = {
  stopped?: boolean;
  startup: { available: boolean; enabled: boolean; message: string };
  startupGate?: Promise<void>;
  update: {
    version: string;
    machine: boolean;
    architecture: "arm64" | "x64";
    state: string;
    next_ms: number | null;
  } | null;
  updateGate?: Promise<void>;
  updateResult: string;
  installGate?: Promise<void>;
  installResult?: "installed" | "current" | "held";
  locationGate?: Promise<void>;
  location: { latitude: number; longitude: number; label: string };
  locations: {
    id: string;
    latitude: number;
    longitude: number;
    label: string;
  }[];
  desktop: ReturnType<typeof desktopFixture>;
  library: ReturnType<typeof libraryFixture>;
  methodErrors: Record<string, { code: string; message: string; help: string }>;
  libraryEdits?: unknown[];
  importDocument?: string | null;
  workspaceApp?: string | null;
  capturedApps?: (string | null)[];
  checkedApps?: boolean[];
  fileGate?: Promise<void>;
  desktopGate?: Promise<void>;
  tilePreviewGate?: Promise<void>;
  legacyDrop?: boolean;
  calls: Message[];
  error?: { code: string; message: string; help: string };
  loadError?: { code: string; message: string; help: string };
  saveGate?: Promise<void>;
  loadGate?: Promise<void>;
  config?: Record<string, unknown>;
  shortcuts?: {
    hook_enabled: boolean;
    mode: string;
    paused: boolean;
    emergency: string;
    bindings: { chord: string; commands: string[] }[];
  };
  shortcutsError?: { code: string; message: string; help: string };
  overview?: {
    managed_windows: number;
    active_workspace: string | null;
    workspaces: { name: string; windows: number; active: boolean }[];
  };
  application?: { state: string; message: string };
};
function desktopFixture() {
  const bounds = { x: 0, y: 0, width: 1920, height: 1080 };
  const window = (
    id: string,
    process: string,
    title: string,
    workspace: string,
    x: number,
  ) => ({
    id,
    process_id: "4000",
    process_birth: "134391583249052813",
    title,
    process,
    class: "FixtureWindow",
    workspace,
    monitor_id: "3229624234",
    rect: { x, y: 0, width: 960, height: 1080 },
    state: {
      focused: id === "9007199254740993",
      visible: workspace === "1",
      floating: false,
      fullscreen: false,
      suspended: false,
      can_drop: true,
      can_pin: true,
      can_stash: true,
      pinned: false,
      scratchpad: false,
      scratchpad_shown: false,
      scratchpad_name: undefined as string | undefined,
    },
    rules: [
      {
        index: 2,
        commands: ["move-to-workspace 1"],
        matches: [
          {
            index: 0,
            matched: true,
            conditions: [
              {
                field: "process",
                operator: "equals",
                value: process,
                matched: true,
              },
            ],
          },
        ],
      },
    ],
  });
  return {
    generation: "4000:134391583249052813",
    revision: "12345678901234567890",
    paused: false,
    session_suspended: false,
    total_windows: 3,
    truncated: false,
    rule_evaluation: "current-metadata",
    active_workspace: "1",
    undo: {
      available: true,
      label: "Undo resize",
      redo_label: null as string | null,
      reason: null as string | null,
    },
    workspaces: [
      { name: "1", monitor_id: "3229624234", active: true, windows: 2, bounds },
      {
        name: "2",
        monitor_id: "3229624234",
        active: false,
        windows: 1,
        bounds,
      },
      {
        name: "3",
        monitor_id: "3229624234",
        active: false,
        windows: 0,
        bounds,
      },
    ],
    windows: [
      window("9007199254740993", "Code", "Project notes", "1", 0),
      window("9007199254740994", "Arc", "Research browser", "1", 960),
      window("9007199254740995", "Code", "Second project", "2", 0),
    ],
  };
}
function libraryFixture() {
  const themes = ["Linen", "Slate", "Forest"].map((name) => ({
    kind: "theme",
    name,
    builtin: true,
    values: {
      theme: "system",
      palette: {
        terracotta: "#4d7056",
        base: "#202020",
        surface0: "#303030",
        text: "#ffffff",
      },
      "light-palette": { terracotta: "#4d7056" },
      bar: { background: "base" },
    } as Record<string, unknown>,
  }));
  return {
    source: "library-v1" as string | null,
    entries: [
      ...themes,
      {
        kind: "profile",
        name: "Moon Default",
        builtin: true,
        values: {
          appearance: { palette: defaults.palette },
          workspaces: defaults.workspaces,
        } as Record<string, unknown>,
      },
    ],
  };
}

const original = "# fixture preferences\ntheme='dark'\n";
const personalRule = {
  commands: ["set-floating"],
  matches: [{ process: { equals: "FixtureApp" } }],
};

async function open(
  page: Page,
  overrides: Record<string, unknown> = {},
  initial: Pick<
    Host,
    "loadGate" | "loadError" | "shortcuts" | "shortcutsError" | "stopped"
  > & {
    waitForUi?: boolean;
    startPage?: "General" | "Shortcuts" | "Overview";
  } = {},
): Promise<Host> {
  const host: Host = {
    stopped: initial.stopped,
    update: {
      version: "2026.12.28-0",
      machine: true,
      architecture: "x64",
      state: "current",
      next_ms: Date.now() + 30 * 60_000,
    },
    updateResult: "current",
    startup: {
      available: true,
      enabled: true,
      message: "Moon launches when you sign in.",
    },
    location: {
      latitude: -33.87,
      longitude: 151.21,
      label: "Current location",
    },
    locations: [
      {
        id: "1",
        latitude: -33.87,
        longitude: 151.21,
        label: "Sydney, New South Wales, Australia",
      },
      {
        id: "2",
        latitude: 46.14,
        longitude: -60.18,
        label: "Sydney, Nova Scotia, Canada",
      },
    ],
    desktop: desktopFixture(),
    library: libraryFixture(),
    methodErrors: {},
    calls: [],
    loadGate: initial.loadGate,
    loadError: initial.loadError,
    shortcutsError: initial.shortcutsError,
    shortcuts: initial.shortcuts ?? {
      hook_enabled: true,
      mode: "default",
      paused: false,
      emergency: "ctrl+alt+shift+f12",
      bindings: [
        { chord: "alt+h", commands: ["focus left"] },
        { chord: "alt+2", commands: ["workspace 2"] },
        { chord: "alt+shift+2", commands: ["move-to-workspace 2 --follow"] },
      ],
    },
    overview: {
      managed_windows: 4,
      active_workspace: "1",
      workspaces: [
        { name: "1", windows: 2, active: true },
        { name: "2", windows: 2, active: false },
        { name: "3", windows: 0, active: false },
      ],
    },
    application: {
      state: "loaded",
      message: "Saved and loaded by Moon.",
    },
  };
  const config = {
    ...structuredClone(defaults),
    ...structuredClone(overrides),
  };
  const snapshot = {
    source: original,
    config,
    overrides,
    defaults,
    schema: {},
  };
  const loaded = {
    snapshot,
    path: "C:\\OwnedTest\\config.toml",
    version: "2026.12.28-0",
    get runtime() {
      return {
        running: !host.stopped,
        message: host.stopped
          ? "Moon is stopped."
          : "Connected to the test fixture.",
        stats: host.stopped
          ? undefined
          : {
              managed_windows: 4,
              paused: host.desktop.paused,
              session_suspended: host.desktop.session_suspended,
            },
      };
    },
  };
  await page.exposeFunction("__moonTestRequest", async (raw: string) => {
    const message = JSON.parse(raw) as Message;
    host.calls.push(structuredClone(message));
    if (message.method === "load") {
      await host.loadGate;
      if (host.loadError)
        return { id: message.id, ok: false, error: host.loadError };
    }
    if (message.method === "save") {
      await host.saveGate;
      if (host.error) return { id: message.id, ok: false, error: host.error };
      return {
        id: message.id,
        ok: true,
        result: {
          data: {
            ...loaded,
            snapshot: {
              ...snapshot,
              config: host.config ?? config,
              source: "# saved fixture\n",
            },
          },
          message: "Saved and loaded by Moon.",
        },
      };
    }
    if (host.methodErrors[message.method])
      return {
        id: message.id,
        ok: false,
        error: host.methodErrors[message.method],
      };
    if (message.method === "start-moon") {
      host.stopped = false;
      return { id: message.id, ok: true, result: null };
    }
    if (
      host.stopped &&
      ["desktop", "overview", "shortcuts"].includes(message.method)
    )
      return {
        id: message.id,
        ok: false,
        error: { code: "stopped", message: "Moon is not running." },
      };
    if (message.method === "update-status")
      return { id: message.id, ok: true, result: host.update };
    if (message.method === "update-check") {
      await host.updateGate;
      return { id: message.id, ok: true, result: host.updateResult };
    }
    if (message.method === "update-install") {
      await host.installGate;
      const result = host.installResult ?? "installed";
      if (result === "installed" && host.update) {
        host.update.version = host.updateResult;
        host.update.state = "pending";
      }
      return { id: message.id, ok: true, result };
    }
    if (message.method === "startup-status")
      return { id: message.id, ok: true, result: host.startup };
    if (message.method === "startup-set") {
      await host.startupGate;
      host.startup = {
        ...host.startup,
        enabled: message.params.enabled as boolean,
      };
      return { id: message.id, ok: true, result: host.startup };
    }
    if (message.method === "location-current") {
      await host.locationGate;
      return { id: message.id, ok: true, result: host.location };
    }
    if (message.method === "location-search")
      return { id: message.id, ok: true, result: { results: host.locations } };
    if (message.method === "capture-workspace-apps") {
      await host.fileGate;
      return { id: message.id, ok: true, result: host.capturedApps ?? [] };
    }
    if (message.method === "check-workspace-apps") {
      await host.fileGate;
      return {
        id: message.id,
        ok: true,
        result:
          host.checkedApps ?? (message.params.apps as string[]).map(() => true),
      };
    }
    if (message.method === "pick-workspace-app") {
      await host.fileGate;
      return { id: message.id, ok: true, result: host.workspaceApp ?? null };
    }
    if (message.method === "library-import-file") {
      await host.fileGate;
      return {
        id: message.id,
        ok: true,
        result: host.importDocument ? { document: host.importDocument } : null,
      };
    }
    if (message.method === "library-export-file") {
      await host.fileGate;
      return { id: message.id, ok: true, result: { saved: true } };
    }
    if (message.method === "desktop") {
      await host.desktopGate;
      return { id: message.id, ok: true, result: host.desktop };
    }
    if (message.method === "tile-drop") {
      if (message.params.preview) await host.tilePreviewGate;
      const target = host.desktop.windows.find(
        (w) => w.id === (message.params.target as { id: string }).id,
      )!.rect;
      const source = host.desktop.windows.find(
        (w) => w.id === (message.params.source as { id: string }).id,
      )!.rect;
      // A split can redistribute space after the source leaves its slot.
      return {
        id: message.id,
        ok: true,
        result: {
          ...(message.params.zone === "center" && !host.legacyDrop
            ? { return_rect: source }
            : {}),
          rect:
            message.params.zone === "center"
              ? target
              : message.params.zone === "top"
                ? { ...target, height: 520 }
                : { x: 192, y: 108, width: 768, height: 810 },
        },
      };
    }
    if (message.method === "previews")
      return {
        id: message.id,
        ok: true,
        result: { shown: [], unavailable: [] },
      };
    if (message.method === "library-list")
      return { id: message.id, ok: true, result: host.library };
    if (message.method === "library-apply")
      return {
        id: message.id,
        ok: true,
        result: {
          edits: host.libraryEdits ?? [
            { op: "set", path: ["theme"], value: "light" },
            { op: "set", path: ["borders", "focused"], value: "#4d7056" },
          ],
        },
      };
    if (message.method === "library-export")
      return {
        id: message.id,
        ok: true,
        result: {
          document: JSON.stringify({
            version: 1,
            kind: message.params.kind,
            name: message.params.name,
            values: { theme: "system" },
          }),
        },
      };
    if (
      [
        "library-save",
        "library-rename",
        "library-delete",
        "library-import",
      ].includes(message.method)
    ) {
      if (message.params.expected_source !== host.library.source)
        return {
          id: message.id,
          ok: false,
          error: {
            code: "conflict",
            message: "The library changed. Refresh it before saving again.",
            help: "Your desktop configuration was not changed.",
          },
        };
      const imported =
        message.method === "library-import"
          ? (JSON.parse(String(message.params.document)) as {
              kind: string;
              name: string;
              values: Record<string, unknown>;
            })
          : undefined;
      const kind = imported?.kind ?? String(message.params.kind);
      const name = imported?.name ?? String(message.params.name);
      if (message.method === "library-delete")
        host.library.entries = host.library.entries.filter(
          (entry) => entry.kind !== kind || entry.name !== name,
        );
      else if (message.method === "library-rename")
        host.library.entries = host.library.entries.map((entry) =>
          entry.kind === kind && entry.name === name
            ? { ...entry, name: String(message.params.new_name) }
            : entry,
        );
      else {
        host.library.entries = host.library.entries.filter(
          (entry) => entry.kind !== kind || entry.name !== name,
        );
        host.library.entries.push({
          kind,
          name,
          builtin: false,
          values: imported?.values ?? {
            theme: "dark",
            workspaces: defaults.workspaces,
          },
        });
      }
      host.library.source = `library-v${host.calls.length}`;
      return { id: message.id, ok: true, result: host.library };
    }
    if (message.method === "shortcuts" && host.shortcutsError)
      return { id: message.id, ok: false, error: host.shortcutsError };
    return {
      id: message.id,
      ok: true,
      result:
        message.method === "load"
          ? host.config
            ? {
                ...loaded,
                snapshot: {
                  ...snapshot,
                  config: host.config,
                  source: "# externally saved fixture\n",
                },
              }
            : loaded
          : message.method === "status"
            ? loaded.runtime
            : message.method === "shortcuts"
              ? host.shortcuts
              : message.method === "overview"
                ? host.overview
                : message.method === "application-status"
                  ? host.application
                  : {},
    };
  });
  await page.addInitScript((startPage) => {
    const target = window as unknown as {
      moonStartPage: "General" | "Shortcuts" | "Overview";
      ipc: { postMessage(raw: string): void };
      __moonTestRequest(raw: string): Promise<unknown>;
      moonReceive(reply: unknown): void;
      __moonReady: { id: number; heading: string | null; buttons: string[] }[];
    };
    target.moonStartPage = startPage;
    target.__moonReady = [];
    target.ipc = {
      postMessage: (raw) => {
        const message = JSON.parse(raw) as { id: number; method: string };
        if (message.method === "ready") {
          target.__moonReady.push({
            id: message.id,
            heading: document.querySelector("h1")?.textContent ?? null,
            buttons: Array.from(
              document.querySelectorAll("button"),
              (button) => button.textContent ?? "",
            ),
          });
          return;
        }
        void target
          .__moonTestRequest(raw)
          .then((reply) => target.moonReceive(reply));
      },
    };
  }, initial.startPage ?? "General");
  await page.route("http://moon.settings/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const file = path === "/" ? "index.html" : path.slice(1);
    if (
      ![
        "index.html",
        "app.js",
        "styles.css",
        "moon.svg",
        "moon-symbols.ttf",
        "moon-bar.ttf",
      ].includes(file)
    ) {
      await route.abort();
      return;
    }
    const type = file.endsWith(".ttf")
      ? "font/ttf"
      : file.endsWith(".js")
        ? "text/javascript"
        : file.endsWith(".css")
          ? "text/css"
          : file.endsWith(".svg")
            ? "image/svg+xml"
            : "text/html";
    await route.fulfill({
      status: 200,
      contentType: type,
      body: await readFile(new URL(`../dist/${file}`, import.meta.url)),
    });
  });
  await page.goto("http://moon.settings/");
  if (initial.waitForUi !== false)
    await expect(
      page.getByRole("heading", {
        name: initial.startPage ?? "General",
        exact: true,
      }),
    ).toBeVisible();
  return host;
}

async function readyNotifications(page: Page) {
  return page.evaluate(
    () =>
      (
        window as unknown as {
          __moonReady: {
            id: number;
            heading: string | null;
            buttons: string[];
          }[];
        }
      ).__moonReady,
  );
}
async function navigate(page: Page, name: string): Promise<void> {
  await page
    .getByRole("navigation", { name: "Settings pages" })
    .getByRole("button", { name, exact: true })
    .click();
  await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
}
async function change(page: Page, label: string, value: string): Promise<void> {
  const field = page.getByLabel(label, { exact: true });
  await field.fill(value);
  await field.press("Tab");
}
function saveCalls(host: Host): Message[] {
  return host.calls.filter((call) => call.method === "save");
}

test("startup: ready follows the loaded interface and is not a host request", async ({
  page,
}) => {
  const host = await open(page);
  const notices = await readyNotifications(page);
  expect(notices).toHaveLength(1);
  expect(notices[0]).toMatchObject({ id: 0, heading: "General" });
  expect(notices[0]!.buttons).toContain("Save changes");
  expect(host.calls.map((call) => call.method)).toEqual([
    "load",
    "overview",
    "startup-status",
  ]);
  await navigate(page, "Appearance");
  expect(await readyNotifications(page)).toHaveLength(1);
});

test("startup: ready remains unsent while initial configuration is pending", async ({
  page,
}) => {
  let release!: () => void;
  const loadGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const host = await open(page, {}, { loadGate, waitForUi: false });
  await expect.poll(() => host.calls.length).toBe(1);
  expect(await readyNotifications(page)).toEqual([]);
  await expect(
    page.getByRole("heading", { name: "General", exact: true }),
  ).toHaveCount(0);
  release();
  await expect(
    page.getByRole("heading", { name: "General", exact: true }),
  ).toBeVisible();
  expect(await readyNotifications(page)).toHaveLength(1);
});

test("startup: ready follows a usable error page and retry never resends it", async ({
  page,
}) => {
  const host = await open(
    page,
    {},
    {
      loadError: {
        code: "fixture",
        message: "Configuration is unavailable.",
        help: "Try again.",
      },
      waitForUi: false,
    },
  );
  await expect(
    page.getByRole("heading", {
      name: "Let’s get Settings ready",
      exact: true,
    }),
  ).toBeVisible();
  const notices = await readyNotifications(page);
  expect(notices).toHaveLength(1);
  expect(notices[0]).toEqual({
    id: 0,
    heading: "Let’s get Settings ready",
    buttons: ["Try again", "Show current shortcuts", "Open configuration"],
  });
  await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect.poll(() => host.calls.length).toBe(2);
  expect(await readyNotifications(page)).toHaveLength(1);
  host.loadError = undefined;
  await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "General", exact: true }),
  ).toBeVisible();
  expect(await readyNotifications(page)).toHaveLength(1);
});

test("App rules turn off independently, retain editing and discard without changing the desktop", async ({
  page,
}) => {
  const rules = [
    {
      commands: ["move-to-workspace 3"],
      matches: [{ process: { equals: "Notes" } }],
    },
    { ...personalRule, "game-mode": "always" },
    { commands: ["ignore"], matches: [{ process: { equals: "Meeting" } }] },
  ];
  const host = await open(page, { rules });
  await navigate(page, "Rules");
  const toggle = page.getByRole("checkbox", {
    name: "Enabled for rule 2",
    exact: true,
  });
  const save = page.getByRole("button", { name: "Save changes", exact: true });
  await expect(toggle).toBeChecked();
  await toggle.focus();
  await toggle.press("Space");
  await expect(toggle).not.toBeChecked();
  await expect(toggle).toBeFocused();
  await expect(toggle).toHaveAccessibleDescription(/skip this rule/);
  await toggle.evaluate((node) => node.scrollIntoView({ block: "center" }));
  await toggle.focus();
  await page.screenshot({
    path: "../../target/settings-polish/disabled-rule.png",
    animations: "disabled",
  });
  await expect(
    page.getByLabel("Game mode", { exact: true }).nth(1),
  ).toBeEnabled();
  await expect(
    page.getByRole("checkbox", { name: "Enabled for rule 1" }),
  ).toBeChecked();
  await toggle.check();
  await expect(save).toBeDisabled();
  await toggle.uncheck();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(toggle).toBeChecked();
  await toggle.uncheck();
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await page
    .getByRole("button", { name: "Discard changes", exact: true })
    .click();
  await expect(toggle).toBeChecked();
  expect(saveCalls(host)).toHaveLength(0);
  await toggle.uncheck();
  await page.getByText("View the rules Moon provides", { exact: true }).click();
  await expect(
    page.getByRole("checkbox", { name: /Enabled for rule/ }),
  ).toHaveCount(3);
  await navigate(page, "Overview");
  await navigate(page, "Rules");
  await expect(toggle).not.toBeChecked();
  expect(
    host.calls.filter((call) =>
      ["window-action", "desktop-action", "save"].includes(call.method),
    ),
  ).toHaveLength(0);
  await save.click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["rules"],
      value: [rules[0], { ...rules[1], enabled: false }, rules[2]],
    },
  ]);
});

test("A saved disabled rule opens unchecked and keeps its matches when enabled again", async ({
  page,
}) => {
  const disabled = { ...personalRule, enabled: false, "game-mode": "never" };
  const host = await open(page, { rules: [disabled] });
  await page.setViewportSize({ width: 740, height: 540 });
  await navigate(page, "Rules");
  const toggle = page.getByRole("checkbox", { name: "Enabled for rule 1" });
  await expect(toggle).not.toBeChecked();
  await expect(toggle).toHaveAccessibleDescription(/Moon skips this rule/);
  await expect(page.getByLabel("Game mode", { exact: true })).toHaveValue(
    "never",
  );
  await toggle.check();
  await expect(toggle).toHaveAccessibleDescription(/turn this rule back on/);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["rules"], value: [{ ...disabled, enabled: true }] },
  ]);
});

test("Removing a disabled rule does not change the saved status of the next row", async ({
  page,
}) => {
  await open(page, {
    rules: [
      { ...personalRule, enabled: false },
      { commands: ["pin"], matches: [{ process: { equals: "Mail" } }] },
    ],
  });
  await navigate(page, "Rules");
  await page
    .getByRole("button", { name: "Remove", exact: true })
    .first()
    .click();
  const toggle = page.getByRole("checkbox", { name: "Enabled for rule 1" });
  await expect(toggle).toBeChecked();
  await expect(toggle).toHaveAccessibleDescription("");
  await toggle.uncheck();
  await expect(toggle).toHaveAccessibleDescription(/skip this rule/);
});

test("Overview points to disabled rules with equivalent handwritten settings", async ({
  page,
}) => {
  const host = await open(page, {
    rules: [
      {
        enabled: false,
        matches: [{ process: { equals: "CODE.EXE" } }],
        commands: ["move-to-workspace 1"],
      },
      {
        matches: [{ process: { equals: "Code" } }],
        enabled: false,
        "game-mode": "always",
      },
    ],
  });
  await navigate(page, "Overview");
  for (const [action, index] of [
    ["workspace", 1],
    ["game", 2],
  ] as const) {
    await page
      .getByRole("button", { name: "Options for Project notes" })
      .click();
    await page.getByRole("button", { name: "Create app rule" }).click();
    await page.getByLabel("Rule behavior").selectOption(action);
    await page.getByRole("button", { name: "Add rule to draft" }).click();
    await expect(
      page.getByText(`Rule ${index} is disabled. Turn it on in App rules.`),
    ).toBeVisible();
  }
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  expect(saveCalls(host)).toHaveLength(0);
});

test("sequential rule edits retain commands and every matcher in the submitted personal overlay", async ({
  page,
}) => {
  const host = await open(page, { rules: [structuredClone(personalRule)] });
  await navigate(page, "Rules");
  await page.getByText("Advanced commands", { exact: true }).click();
  await change(page, "Commands · one per line", "move-to-workspace 2");
  await page
    .getByText("Match 1 · when these conditions match", { exact: true })
    .click();
  await change(page, "process value", "ChangedFixture");
  await change(page, "class value", "OwnedWindow");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params).toEqual({
    expected_source: original,
    edits: [
      {
        op: "set",
        path: ["rules"],
        value: [
          {
            commands: ["move-to-workspace 2"],
            matches: [
              {
                process: { equals: "ChangedFixture" },
                class: { equals: "OwnedWindow" },
              },
            ],
          },
        ],
      },
    ],
  });
});

test("game settings save a selected executable, per-app overrides and shortcut passthrough", async ({
  page,
}) => {
  const personal = structuredClone(personalRule);
  const host = await open(page, { rules: [personal] });
  await navigate(page, "General");
  await page.getByLabel("Detect fullscreen games", { exact: true }).uncheck();
  await page.getByLabel("Pass every key to the game", { exact: true }).check();
  await page.getByRole("button", { name: "Manage game rules" }).click();
  await page.getByLabel("Game mode", { exact: true }).selectOption("never");
  await page.getByRole("button", { name: "Add game", exact: true }).click();
  const game = page.locator(".list-card").last();
  await expect(game.getByLabel("Game mode", { exact: true })).toHaveValue(
    "always",
  );
  const chooser = page.waitForEvent("filechooser");
  await game.getByRole("button", { name: "Choose an executable…" }).click();
  await (
    await chooser
  ).setFiles({
    name: "Race.EXE",
    mimeType: "application/octet-stream",
    buffer: Buffer.from([]),
  });
  await expect(game.getByLabel("App name", { exact: true })).toHaveValue(
    "Race",
  );
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  const edits = saveCalls(host)[0]!.params.edits;
  expect(edits).toEqual(
    expect.arrayContaining([
      { op: "set", path: ["gaming", "automatic"], value: false },
      { op: "set", path: ["gaming", "pass-every-key"], value: true },
      {
        op: "set",
        path: ["rules"],
        value: [
          { ...personal, "game-mode": "never" },
          {
            commands: [],
            "game-mode": "always",
            matches: [{ process: { equals: "Race" } }],
          },
        ],
      },
    ]),
  );
});

test("workspace rename and icon survive reordering", async ({ page }) => {
  const host = await open(page, {
    workspaces: [{ name: "Work", icon: "W" }, { name: "Play" }],
  });
  await navigate(page, "Workspaces");
  const cards = page.locator(".list-card");
  await cards.nth(0).getByLabel("Name", { exact: true }).fill("Code");
  await cards.nth(0).getByLabel("Name", { exact: true }).press("Tab");
  await cards
    .nth(0)
    .getByRole("textbox", { name: /^Icon for workspace / })
    .fill("C");
  await cards
    .nth(0)
    .getByRole("textbox", { name: /^Icon for workspace / })
    .press("Tab");
  await cards
    .nth(0)
    .getByRole("button", { name: /^Move down:/ })
    .click();
  await expect(cards.nth(1).getByLabel("Name", { exact: true })).toHaveValue(
    "Code",
  );
  await expect(
    cards.nth(1).getByRole("textbox", { name: /^Icon for workspace / }),
  ).toHaveValue("C");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["workspaces"],
      value: [{ name: "Play" }, { name: "Code", icon: "C" }],
    },
  ]);
});

test("Workspace apps support browsing, manual paths, reordering and atomic draft changes", async ({
  page,
}) => {
  const host = await open(page, {
    workspaces: [{ name: "Work" }, { name: "Play" }],
  });
  await navigate(page, "Workspaces");
  const launch = page.getByRole("button", { name: "Apps on switch for Work" });
  await launch.click();
  const dialog = page.getByRole("dialog");
  const code = "C:\\Program Files\\Code\\Code.exe";
  const shell = "D:\\Apps\\Terminal.EXE";
  const first = dialog.getByLabel("App 1 path");
  const second = dialog.getByLabel("App 2 path");
  await first.fill(code);
  await dialog.getByRole("button", { name: "Browse for app 1" }).click();
  await expect(first).toBeFocused();
  await expect(first).toHaveValue(code);
  await dialog.getByRole("button", { name: "Add app" }).click();
  host.workspaceApp = shell;
  await dialog.getByRole("button", { name: "Browse for app 2" }).click();
  await expect(second).toHaveValue(shell);
  await dialog.getByRole("button", { name: "Move app 2 up" }).click();
  await expect(first).toBeFocused();
  await expect(first).toHaveValue(shell);
  await expect(second).toHaveValue(code);
  await page.screenshot({
    path: "../../target/settings-polish/workspace-launch.png",
    animations: "disabled",
  });
  await dialog.getByRole("button", { name: "Update draft" }).click();
  await expect(launch).toBeFocused();
  await expect(page.locator(".workspace-apps").first()).toContainText(
    "Terminal · Code",
  );
  await launch.click();
  await dialog.getByRole("button", { name: "Remove app 2" }).click();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".workspace-apps").first()).toContainText(
    "Terminal · Code",
  );
  const work = page.locator(".list-card").first();
  const name = work.getByRole("textbox", { name: "Name", exact: true });
  await name.fill("Play");
  await expect(name).toHaveAttribute("aria-invalid", "true");
  await expect(
    page.getByRole("button", { name: "Save this setup" }),
  ).toBeDisabled();
  const save = page.getByRole("button", { name: "Save changes", exact: true });
  await expect(save).toBeDisabled();
  await navigate(page, "Advanced");
  await navigate(page, "Workspaces");
  await expect(name).toHaveValue("Play");
  await name.fill("Studio");
  await expect(
    page.getByRole("button", { name: "Save this setup" }),
  ).toBeEnabled();
  await work.getByRole("button", { name: /^Move down:/ }).click();
  await expect(page.locator(".workspace-apps").last()).toContainText(
    "Terminal · Code",
  );
  await page
    .locator(".list-card")
    .last()
    .getByRole("button", { name: "Remove", exact: true })
    .click();
  await expect(dialog).toContainText("also removes its list of apps");
  await dialog.getByRole("button", { name: "Remove workspace" }).click();
  await expect(page.locator(".list-card")).toHaveCount(1);
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(page.locator(".workspace-apps").last()).toContainText(
    "Terminal · Code",
  );
  expect(saveCalls(host)).toHaveLength(0);
  await save.click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["workspace-launch"],
      value: [{ workspace: "Studio", apps: [shell, code] }],
    },
    {
      op: "set",
      path: ["workspaces"],
      value: [{ name: "Play" }, { name: "Studio" }],
    },
  ]);
});

test("Capture tiled apps reviews conflicts, restores local edits and saves one workspace", async ({
  page,
}) => {
  const mail = "C:\\Office\\Mail.exe";
  const editor = "C:\\Apps\\Editor.exe";
  const shell = "D:\\Local tools\\Shell.exe";
  const other = { workspace: "Home", apps: [mail] };
  const host = await open(page, {
    workspaces: [{ name: "Work" }, { name: "Home" }],
    "workspace-launch": [{ workspace: "Work", apps: ["C:\\Old.exe"] }, other],
  });
  host.capturedApps = [editor, "D:\\Editor.EXE", mail, null];
  await navigate(page, "Workspaces");
  const launch = page.getByRole("button", { name: "Apps on switch for Work" });
  const dialog = page.getByRole("dialog");
  const capture = dialog.getByRole("button", { name: "Capture tiled apps" });
  const apply = dialog.getByRole("button", { name: "Update draft" });
  const field = (index: number) =>
    dialog.getByLabel(`App ${index} path`, { exact: true });
  await launch.click();
  expect(
    host.calls.filter((call) => call.method === "capture-workspace-apps"),
  ).toEqual([]);
  await field(1).fill("D:\\Draft.exe");
  await capture.click();
  await expect(dialog).toContainText("Previous list · Draft");
  await expect(dialog).toContainText(
    "A matching app rule can send a window to another workspace",
  );
  await expect(field(2)).toHaveAccessibleDescription(/already in this list/);
  await expect(field(3)).toHaveAccessibleDescription(
    /already assigned to Home/,
  );
  await expect(field(4)).toHaveAccessibleDescription(/Browse for the app/);
  await expect(apply).toBeDisabled();
  await page.screenshot({
    path: "../../target/settings-polish/capture-review.png",
    animations: "disabled",
  });
  await dialog.getByRole("button", { name: "Restore previous list" }).click();
  await expect(field(1)).toHaveValue("D:\\Draft.exe");
  await apply.click();
  await launch.click();
  await capture.click();
  await expect(field(1)).toHaveValue(editor);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(launch).toBeFocused();
  await launch.click();
  await expect(field(1)).toHaveValue("D:\\Draft.exe");
  await capture.click();
  await dialog.getByRole("button", { name: "Remove app 3" }).click();
  await dialog.getByRole("button", { name: "Remove app 2" }).click();
  await field(2).fill(shell);
  await dialog.getByRole("button", { name: "Move app 2 up" }).click();
  await expect(field(1)).toBeFocused();
  await expect(field(1)).toHaveValue(shell);
  await dialog.getByRole("button", { name: "Add app" }).click();
  await expect(field(3)).toBeFocused();
  await expect(dialog).not.toContainText("couldn’t read a local executable");
  await expect(apply).toBeDisabled();
  await dialog.getByRole("button", { name: "Remove app 3" }).click();
  host.checkedApps = [true, false];
  await apply.click();
  await expect(field(2)).toBeFocused();
  await expect(field(2)).toHaveAccessibleDescription(/local executable/);
  host.workspaceApp = editor;
  host.checkedApps = [true, true];
  await dialog.getByRole("button", { name: "Browse for app 2" }).click();
  await apply.click();
  await expect(launch).toBeFocused();
  expect(saveCalls(host)).toHaveLength(0);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["workspace-launch"],
      value: [{ workspace: "Work", apps: [shell, editor] }, other],
    },
  ]);
  for (const call of host.calls.filter(
    (c) => c.method === "capture-workspace-apps",
  ))
    expect(call.params).toEqual({ workspace: "Work" });
  expect(
    host.calls.some((call) =>
      ["window-action", "desktop-action", "start-moon"].includes(call.method),
    ),
  ).toBe(false);
});

test("Capture tiled apps handles empty, unavailable and late replies without changing a draft", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Workspaces");
  const launch = page.getByRole("button", {
    name: "Apps on switch for 1",
    exact: true,
  });
  await launch.click();
  const dialog = page.getByRole("dialog");
  const capture = dialog.getByRole("button", { name: "Capture tiled apps" });
  const first = dialog.getByLabel("App 1 path");
  await first.fill("C:\\Draft.exe");
  await capture.click();
  await expect(dialog).toContainText("No eligible tiles");
  host.methodErrors["capture-workspace-apps"] = {
    code: "io",
    message: "Resume Moon before capturing.",
    help: "",
  };
  await capture.click();
  await expect(dialog).toContainText("Resume Moon");
  await expect(first).toHaveValue("C:\\Draft.exe");
  delete host.methodErrors["capture-workspace-apps"];
  let resume!: () => void;
  host.fileGate = new Promise<void>((resolve) => {
    resume = resolve;
  });
  host.capturedApps = ["D:\\Late.exe"];
  await capture.click();
  await expect(capture).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(launch).toBeFocused();
  await launch.click();
  resume();
  await expect(first).toHaveValue("");
  await expect(capture).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
});

test("Capture tiled apps keeps excess rows visible and checks both limits before applying", async ({
  page,
}) => {
  const workspaces = Array.from({ length: 7 }, (_, i) => ({
    name: String(i + 1),
  }));
  const host = await open(page, {
    workspaces,
    "workspace-launch": workspaces.slice(0, 5).map(({ name }) => ({
      workspace: name,
      apps: Array.from({ length: 12 }, (_, j) => `C:\\App${name}-${j}.exe`),
    })),
  });
  host.capturedApps = Array.from({ length: 13 }, (_, i) => `C:\\App${i}.exe`);
  await navigate(page, "Workspaces");
  const dialog = page.getByRole("dialog");
  for (const [name, limit] of [
    ["1", 12],
    ["7", 4],
  ] as const) {
    await page
      .getByRole("button", { name: `Apps on switch for ${name}`, exact: true })
      .click();
    await dialog.getByRole("button", { name: "Capture tiled apps" }).click();
    await expect(dialog.getByLabel("App 13 path")).toHaveValue("C:\\App12.exe");
    const apply = dialog.getByRole("button", { name: "Update draft" });
    await expect(apply).toBeDisabled();
    await expect(dialog).toContainText(`Keep up to ${limit}`);
    await page.setViewportSize({ width: 740, height: 540 });
    expect(
      await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth),
    ).toBe(true);
    for (let index = 13; index > limit; index--)
      await dialog
        .getByRole("button", { name: `Remove app ${index}`, exact: true })
        .click();
    await expect(apply).toBeEnabled();
    await page.keyboard.press("Escape");
  }
});

test("Workspace apps validate full paths and unique executable names across workspaces", async ({
  page,
}) => {
  const host = await open(page, {
    workspaces: [{ name: "Office" }, { name: "Home" }],
    "workspace-launch": [
      { workspace: "Office", apps: ["D:\\Office\\Mail.exe"] },
    ],
  });
  await navigate(page, "Workspaces");
  await page.getByRole("button", { name: "Apps on switch for Home" }).click();
  const dialog = page.getByRole("dialog");
  const field = dialog.getByLabel("App 1 path");
  const update = dialog.getByRole("button", { name: "Update draft" });
  await expect(update).toBeDisabled();
  for (const path of [
    "mail.exe",
    "/bin/app.exe",
    "C:\\app.exe --admin",
    '"C:\\App.exe"',
    "\\\\share\\App.exe",
    "C:\\app.lnk",
    "C:\\..\\App.exe",
    "C:\\foo.\\App.exe",
    "C:\\AUX\\App.exe",
    "C:\\CONIN$.exe",
    "C:\\com³.exe",
    "C:\\.exe",
    "C:\\x/y.exe",
    "C:\\a|b.exe",
    "C:\\a\x7fb.exe",
    "C:\\" + "a".repeat(253) + ".exe",
  ]) {
    await field.fill(path);
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(update).toBeDisabled();
  }
  await field.fill("C:\\Apps\\mAiL.EXE");
  await expect(dialog).toContainText("already assigned to Office");
  await expect(update).toBeDisabled();
  await field.fill("C:\\" + "a".repeat(252) + ".exe");
  await expect(update).toBeEnabled();
  await field.fill("C:\\Apps\\Notes.exe");
  await dialog.getByRole("button", { name: "Add app" }).click();
  await dialog.getByLabel("App 2 path").fill("E:\\Notes.Exe");
  await expect(dialog).toContainText("already in this list");
  await expect(update).toBeDisabled();
  await page.setViewportSize({ width: 370, height: 540 });
  await expect
    .poll(() => dialog.evaluate((d) => d.scrollWidth <= d.clientWidth))
    .toBe(true);
  await page.screenshot({
    path: "../../target/settings-polish/workspace-launch-compact.png",
    animations: "disabled",
  });
  await dialog.getByRole("button", { name: "Remove app 2" }).click();
  await expect(update).toBeEnabled();
  await update.click();
  await page.getByRole("button", { name: "Apps on switch for Office" }).click();
  await dialog.getByRole("button", { name: "Remove app 1" }).click();
  await update.click();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["workspace-launch"],
      value: [{ workspace: "Home", apps: ["C:\\Apps\\Notes.exe"] }],
    },
  ]);
});

test("Workspace apps cap per-workspace and global counts and recover from picker failure", async ({
  page,
}) => {
  const workspaces = Array.from({ length: 7 }, (_, i) => ({
    name: String(i + 1),
  }));
  const launches = workspaces.slice(0, 6).map(({ name }, i) => ({
    workspace: name,
    apps: Array.from(
      { length: i === 5 ? 4 : 12 },
      (_, j) => "C:\\Apps\\App" + name + "-" + j + ".exe",
    ),
  }));
  const host = await open(page, { workspaces, "workspace-launch": launches });
  await navigate(page, "Workspaces");
  const dialog = page.getByRole("dialog");
  const add = dialog.getByRole("button", { name: "Add app" });
  await page.getByRole("button", { name: "Apps on switch for 1" }).click();
  await expect(dialog).toContainText("12 apps per workspace");
  await expect(add).toBeDisabled();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Apps on switch for 7" }).click();
  await expect(dialog).toContainText("64 apps across all workspaces");
  await expect(add).toBeDisabled();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Apps on switch for 6" }).click();
  host.methodErrors["pick-workspace-app"] = {
    code: "io",
    message: "Picker unavailable",
    help: "Enter the path manually.",
  };
  await dialog
    .getByRole("button", { name: "Browse for app 1", exact: true })
    .click();
  await expect(dialog).toContainText("Picker unavailable");
  await expect(dialog.getByLabel("App 1 path")).toHaveValue(
    launches[5].apps[0],
  );
  await dialog
    .getByRole("button", { name: "Remove app 1", exact: true })
    .click();
  await expect(dialog).not.toContainText("Picker unavailable");
  await expect(add).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
});

test("Workspace apps stay private when saving setups and cannot be orphaned by profiles or advanced edits", async ({
  page,
}) => {
  const host = await open(page, {
    workspaces: [{ name: "Studio" }],
    "workspace-launch": [
      { workspace: "Studio", apps: ["C:\\Private\\Music.exe"] },
    ],
  });
  await navigate(page, "Workspaces");
  await page.getByRole("button", { name: "Save this setup" }).click();
  await page.getByRole("textbox", { name: "Saved item name" }).fill("Music");
  await page.getByRole("button", { name: "Save to library" }).click();
  await expect(page.getByRole("button", { name: "Apply Music" })).toBeEnabled();
  host.libraryEdits = [
    { op: "set", path: ["workspaces"], value: [{ name: "1" }] },
  ];
  await page.getByRole("button", { name: "Apply Moon Default" }).click();
  await expect(page.getByRole("alert")).toContainText("no workspace named");
  for (const method of ["library-save", "library-apply"])
    expect(
      host.calls.find((call) => call.method === method)!.params.config,
    ).not.toHaveProperty("workspace-launch");
  const save = page.getByRole("button", { name: "Save changes", exact: true });
  await expect(save).toBeDisabled();
  await navigate(page, "Advanced");
  await page.getByText("Workspace details", { exact: true }).click();
  const json = page.getByLabel("Workspace details");
  await json.fill('[{"name":"Show"}]');
  await expect(json).toHaveAttribute("aria-invalid", "true");
  await expect(save).toBeDisabled();
  await json.fill('[{"name":"Studio"}]');
  await navigate(page, "Workspaces");
  await page
    .getByRole("button", { name: "Restore default workspaces" })
    .click();
  await expect(page.getByRole("dialog")).toContainText("removes the app lists");
  await page
    .getByRole("button", { name: "Restore defaults", exact: true })
    .click();
  await save.click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "reset", path: ["workspaces"] },
    { op: "set", path: ["workspace-launch"], value: [] },
  ]);
});

test("single-tile width validates the disabled value and preserves invalid drafts across pages", async ({
  page,
}) => {
  const host = await open(page);
  const field = page.getByRole("spinbutton", {
    name: "Maximum width for a single tile",
  });
  const save = page.getByRole("button", { name: "Save changes", exact: true });
  await expect(field).toHaveValue("0");
  await change(page, "Inner gap", "28");
  for (const invalid of ["-1", "16385", "320.5", "", "319"]) {
    await field.fill(invalid);
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(save).toBeDisabled();
  }
  await navigate(page, "Appearance");
  await page.getByRole("button", { name: "Review errors" }).click();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("319");
  await expect(field).toHaveAccessibleDescription(/at least 320/);
  await field.fill("320");
  await expect(save).toBeEnabled();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(field).toHaveAccessibleDescription(/at least 320/);
  for (const width of ["0", "320", "16384", "1440"]) {
    await field.fill(width);
    await expect(save).toBeEnabled();
  }
  await field.evaluate((node) => node.scrollIntoView({ block: "center" }));
  await expect(field).toBeInViewport({ ratio: 1 });
  await page.screenshot({
    path: "../../target/settings-polish/single-tile-width.png",
    animations: "disabled",
  });
  await save.click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["gaps", "inner"], value: 28 },
    { op: "set", path: ["single-window-max-width"], value: 1440 },
  ]);
});

test("tile size shortcuts save the chosen axis without a default binding", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Shortcuts");
  for (const [key, axis] of [
    ["w", "width"],
    ["e", "height"],
  ] as const) {
    await page.getByRole("button", { name: "Add shortcut" }).click();
    await change(page, "Key chord", `alt+ctrl+${key}`);
    const action = page.getByLabel("Shortcut action", { exact: true });
    await action.selectOption({
      label: `Cycle tile ${axis} through thirds and half`,
    });
    await expect(page.getByLabel("Commands", { exact: true })).toHaveValue(
      `cycle-share ${axis}`,
    );
    if (axis === "height")
      await page.screenshot({
        path: "../../target/settings-polish/cycle-share.png",
        animations: "disabled",
      });
    await page.getByRole("button", { name: "Add", exact: true }).click();
  }
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["bindings", "alt+ctrl+w"],
      value: ["cycle-share width"],
    },
    {
      op: "set",
      path: ["bindings", "alt+ctrl+e"],
      value: ["cycle-share height"],
    },
  ]);
});

test("shortcut actions offer workspace cycling and balance without replacing manual commands", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Shortcuts");
  await page.getByRole("button", { name: "Add shortcut" }).click();
  await change(page, "Key chord", "alt+ctrl+b");
  const action = page.getByLabel("Shortcut action", { exact: true });
  const commands = page.getByLabel("Commands", { exact: true });
  for (const value of ["focus next", "focus previous", "balance"]) {
    await action.selectOption(value);
    await expect(commands).toHaveValue(value);
  }
  await page.screenshot({
    path: "../../target/settings-polish/workspace-actions.png",
    animations: "disabled",
  });
  await commands.fill("balance\nfocus next");
  await expect(action).toHaveValue("");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByLabel("Commands for alt+ctrl+b")).toHaveValue(
    "balance\nfocus next",
  );
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["bindings", "alt+ctrl+b"],
      value: ["balance", "focus next"],
    },
  ]);
});

test("clearing an optional workspace field and disabling weather request removals", async ({
  page,
}) => {
  const host = await open(page, {
    workspaces: [{ name: "Work", icon: "W" }],
    weather: { latitude: 10, longitude: 20, "interval-seconds": 900 },
  });
  await navigate(page, "Workspaces");
  await change(page, "Icon for workspace Work", "");
  await navigate(page, "Bar");
  await page
    .getByText("Coordinates and update interval", { exact: true })
    .click();
  await change(page, "Latitude", "91");
  await expect(page.getByLabel("Latitude", { exact: true })).toHaveAttribute(
    "aria-invalid",
    "true",
  );
  await page
    .getByRole("button", { name: "Turn weather off", exact: true })
    .click();
  await expect(page.getByRole("button", { name: "Review errors" })).toHaveCount(
    0,
  );
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "reset", path: ["workspaces", 0, "icon"] },
    { op: "reset", path: ["weather"] },
  ]);
});

for (const kind of ["validation", "conflict"])
  test(`${kind} save errors retain the draft and exact concurrency token`, async ({
    page,
  }) => {
    const host = await open(page);
    host.error = {
      code: kind,
      message:
        kind === "conflict"
          ? "The configuration changed after these settings were opened."
          : "Inner gap is smaller than the border width.",
      help: "Reload or correct the draft before saving.",
    };
    await change(page, "Inner gap", "28");
    await page
      .getByRole("button", { name: "Save changes", exact: true })
      .click();
    await expect(page.getByRole("alert")).toContainText(host.error.message);
    await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue(
      "28",
    );
    await expect(
      page.getByRole("button", { name: "Save changes", exact: true }),
    ).toBeEnabled();
    await page.keyboard.press("Control+s");
    await expect.poll(() => saveCalls(host).length).toBe(2);
    expect(saveCalls(host).map((call) => call.params.expected_source)).toEqual([
      original,
      original,
    ]);
  });

test("invalid advanced JSON blocks saving and survives navigation until corrected", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Advanced");
  await page.getByText("Command aliases", { exact: true }).click();
  const aliases = page.getByLabel("Command aliases", { exact: true });
  await aliases.fill('{"arrange":["focus left"]}');
  await aliases.fill("{");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  await navigate(page, "General");
  await page.keyboard.press("Control+s");
  expect(saveCalls(host)).toHaveLength(0);
  await navigate(page, "Advanced");
  await expect(aliases).toBeVisible();
  await expect(aliases).toHaveAttribute("aria-invalid", "true");
  await expect(aliases).toHaveValue("{");
  await aliases.fill('{"arrange":["focus right"]}');
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["aliases"], value: { arrange: ["focus right"] } },
  ]);
});

test("dirty close can be cancelled or discarded without saving", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Outer gap", "48");
  const requestClose = () =>
    page.evaluate(() =>
      (
        window as unknown as { moonCloseRequested(): void }
      ).moonCloseRequested(),
    );
  await requestClose();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Cancel", exact: true }),
  ).toBeFocused();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByLabel("Outer gap", { exact: true })).toHaveValue("48");
  expect(host.calls.filter((call) => call.method === "close")).toHaveLength(0);
  await requestClose();
  await page
    .getByRole("button", { name: "Discard and close", exact: true })
    .click();
  await expect
    .poll(() => host.calls.filter((call) => call.method === "close").length)
    .toBe(1);
  expect(saveCalls(host)).toHaveLength(0);
});

test("saving makes the draft inert and returns to the saved state", async ({
  page,
}) => {
  const host = await open(page);
  let release!: () => void;
  host.saveGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  host.config = {
    ...structuredClone(defaults),
    gaps: { inner: 28, outer: 32 },
  };
  await change(page, "Inner gap", "28");
  await page.clock.install();
  await page.keyboard.press("Control+s");
  await expect.poll(() => saveCalls(host).length).toBe(1);
  await page.clock.fastForward(21_000);
  await expect(page.locator(".page")).toHaveAttribute("inert", "");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  release();
  await expect(page.locator(".page")).not.toHaveAttribute("inert", "");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
});

test("keyboard search and navigation expose labels, focus and current page", async ({
  page,
}) => {
  await open(page);
  await page.keyboard.press("Control+f");
  await expect(
    page.getByRole("searchbox", { name: "Find a setting" }),
  ).toBeFocused();
  await page.getByRole("searchbox", { name: "Find a setting" }).fill("border");
  await page.getByRole("button", { name: "Window borders Appearance" }).click();
  const heading = page.getByRole("heading", {
    name: "Window borders",
    exact: true,
  });
  await expect(heading).toBeFocused();
  await expect(heading).toBeInViewport();
  await expect(
    page
      .getByRole("navigation")
      .getByRole("button", { name: "Appearance", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(
    page.getByRole("switch", { name: "Show borders", exact: true }),
  ).toBeChecked();
  await expect(
    page.getByLabel("Border width", { exact: true }),
  ).toHaveAttribute("max", "32");
  await expect(
    page.getByLabel("Corner radius", { exact: true }),
  ).toHaveAttribute("max", "128");
});

test("Section navigation moves keyboard focus and returns it on Escape", async ({
  page,
}) => {
  await open(page);
  const jump = page.getByRole("button", { name: "Jump to section" });
  await jump.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect(
    page.getByRole("button", { name: "Startup", exact: true }),
  ).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(jump).toBeFocused();
  await jump.click();
  await page.getByRole("button", { name: "Space between windows" }).click();
  await expect(
    page.getByRole("heading", { name: "Space between windows" }),
  ).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByLabel("Inner gap", { exact: true })).toBeFocused();
  await navigate(page, "Workspaces");
  await jump.click();
  await page.getByRole("button", { name: "Workspace 9", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Workspace 9", exact: true }),
  ).toBeInViewport();
  await navigate(page, "General");
  await expect(page.locator("h1")).toBeInViewport();
  const refresh = page.getByRole("button", {
    name: "Refresh workspace overview",
  });
  await refresh.focus();
  await refresh.press("Enter");
  await expect(refresh).toBeEnabled();
  await expect(refresh).toBeFocused();
});

test("Settings navigation and controls fit across the sidebar breakpoint with enlarged text", async ({
  page,
}) => {
  await open(page);
  await page.addStyleTag({ content: ":root { font-size: 28px; }" });
  for (const width of [320, 680, 681, 740, 1000]) {
    await page.setViewportSize({ width, height: 720 });
    for (const name of ["General", "Update", "About"]) {
      await navigate(page, name);
      await expect(page.locator(".nav [aria-current]")).toBeInViewport();
      const overflow = await page
        .locator(".sidebar, .brand, .main, .page, .row, .savebar")
        .evaluateAll((elements) =>
          elements
            .filter((el) => el.scrollWidth > el.clientWidth + 1)
            .map((el) => el.className),
        );
      expect(overflow, `${name} at ${width}px`).toEqual([]);
    }
  }
});

test("Narrow search opens the relevant group and accounts for external pause changes", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 720 });
  const host = await open(page);
  const search = page.getByRole("searchbox", { name: "Find a setting" });
  for (const [term, heading] of [
    ["weather", "Weather location"],
    ["release", "Update"],
    ["pause", "Desktop"],
  ]) {
    await search.fill(term);
    await search.press("Enter");
    const destination = page.getByRole("heading", {
      name: heading,
      exact: true,
    });
    await expect(destination).toBeFocused();
    await expect(destination).toBeInViewport();
    await expect(page.locator(".nav [aria-current]")).toBeInViewport({
      ratio: 0.99,
    });
  }
  const pause = page.getByRole("button", { name: "Pause Moon" });
  await pause.focus();
  host.desktop.paused = true;
  await pause.press("Enter");
  const resume = page.getByRole("button", { name: "Resume Moon" });
  await expect(resume).toBeFocused();
  expect(host.calls.some((call) => call.method === "desktop-action")).toBe(
    false,
  );
  host.desktop.paused = false;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(pause).toBeFocused();
  host.desktop.session_suspended = true;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(pause).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Restore windows and stop" }),
  ).toBeDisabled();
});

test("Update checks only on request, survives navigation and preserves draft changes", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "38");
  await navigate(page, "About");
  const updates = page.getByRole("button", { name: "View updates" });
  await updates.click();
  await expect(page.getByText("All users · x64 · Stable")).toBeVisible();
  await expect(page.getByText("2026.12.28-0", { exact: true })).toBeVisible();
  await expect(page.getByText(/^Around /)).toBeVisible();
  await expect(
    page.getByText(/checks for updates about every 30 minutes/),
  ).toBeVisible();
  const checks = () =>
    host.calls.filter((call) => call.method === "update-check");
  expect(checks()).toHaveLength(0);
  let release!: () => void;
  host.updateGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  host.updateResult = "2026.12.28-1";
  const check = page.getByRole("button", { name: "Check for updates" });
  await check.focus();
  await page.keyboard.press("Enter");
  await expect(check).toBeDisabled();
  await expect(page.getByRole("status")).toContainText("Checking for updates");
  await check.dispatchEvent("click");
  await navigate(page, "General");
  release();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("38");
  await navigate(page, "Update");
  await expect(page.getByRole("status")).toContainText(
    "Moon 2026.12.28-1 is available",
  );
  expect(checks()).toHaveLength(1);
  expect(checks()[0]!.params).toEqual({});
  expect(saveCalls(host)).toHaveLength(0);
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["gaps", "inner"], value: 38 },
  ]);
  await expect(page.locator(".savebar")).toBeHidden();
});

test("Update now installs only after a signed offer and preserves unsaved work", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "41");
  await navigate(page, "Update");
  const check = page.locator(".check-update");
  const install = page.locator(".install-update");
  const calls = () =>
    host.calls.filter((call) => call.method === "update-install");
  await expect(install).toBeHidden();
  await install.dispatchEvent("click");
  await check.click();
  await expect(page.getByRole("status")).toContainText("up to date");
  await expect(install).toBeHidden();
  host.updateResult = "2027.01.02-0";
  await check.click();
  await expect(install).toHaveAccessibleName("Update now");
  await expect(install).toBeVisible();
  expect(calls()).toHaveLength(0);
  let complete!: () => void;
  host.installGate = new Promise<void>((resolve) => {
    complete = resolve;
  });
  await install.press("Enter");
  await expect(install).toBeDisabled();
  await expect(check).toBeDisabled();
  await expect(page.getByRole("status")).toContainText(
    "Updating to Moon 2027.01.02-0",
  );
  await install.dispatchEvent("click");
  await check.dispatchEvent("click");
  await navigate(page, "General");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("41");
  await navigate(page, "Update");
  await expect(install).toBeDisabled();
  complete();
  await expect(page.getByRole("status")).toContainText(
    "Moon 2027.01.02-0 is installed",
  );
  await expect(page.getByText("2027.01.02-0", { exact: true })).toBeVisible();
  await expect(install).toBeHidden();
  await expect(
    page.getByText(/This Settings window is still on/),
  ).toBeVisible();
  expect(calls().map((call) => call.params)).toEqual([{}]);
  expect(
    host.calls.filter((call) => call.method === "update-check"),
  ).toHaveLength(2);
  expect(saveCalls(host)).toHaveLength(0);
  await page.getByRole("button", { name: "Save changes" }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["gaps", "inner"], value: 41 },
  ]);
});

test("Update now handles a blocked trial, failed install, and a superseded offer", async ({
  page,
}) => {
  const host = await open(page);
  host.update!.machine = false;
  host.update!.architecture = "arm64";
  host.update!.state = "finishing";
  host.updateResult = "2027.01.02-0";
  await navigate(page, "Update");
  const status = page.getByRole("status");
  const check = page.locator(".check-update");
  const install = page.locator(".install-update");
  await expect(
    page.getByText(/cleaning up the previous version/),
  ).toBeVisible();
  await check.click();
  host.methodErrors["update-install"] = {
    code: "busy",
    message: "Moon is finishing the previous update.",
    help: "Try again.",
  };
  await install.press("Space");
  await expect(status).toContainText("Moon is finishing the previous update.");
  await expect(check).toBeFocused();
  await expect(install).toBeHidden();
  delete host.methodErrors["update-install"];
  host.installResult = "held";
  await check.press("Enter");
  await install.click();
  await expect(status).toContainText("No eligible update");
  await expect(install).toBeHidden();
  await check.click();
  await expect(install).toBeVisible();
  host.update!.version = host.updateResult;
  host.update!.state = "pending";
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(install).toBeHidden();
  await expect(status).not.toContainText("is available");
  await install.dispatchEvent("click");
  await check.click();
  await expect(status).toContainText("up to date");
  await expect(install).toBeHidden();
  expect(
    host.calls.filter((call) => call.method === "update-install"),
  ).toHaveLength(2);
});

test("An update that lands during a check supersedes its result", async ({
  page,
}) => {
  const host = await open(page);
  host.updateResult = "2027.01.02-0";
  let finish!: () => void;
  host.updateGate = new Promise<void>((resolve) => {
    finish = resolve;
  });
  await navigate(page, "Update");
  await page.locator(".check-update").click();
  await expect(page.getByRole("status")).toContainText("Checking for updates");
  host.update!.version = "2027.01.02-1";
  host.update!.state = "pending";
  finish();
  await expect(page.getByRole("status")).toContainText("Moon 2027.01.02-1");
  await expect(page.locator(".install-update")).toBeHidden();
  await expect(page.getByText(/before another update can start/)).toBeVisible();
});

test("A second click at the previous check location cannot install Moon", async ({
  page,
}) => {
  const host = await open(page);
  host.updateResult = "2027.01.02-0";
  await navigate(page, "Update");
  const check = page.locator(".check-update");
  for (const width of [1100, 740, 681, 370, 320]) {
    await page.setViewportSize({ width, height: 780 });
    await expect(check).toBeVisible();
    const box = (await check.boundingBox())!;
    await check.click();
    await expect(page.locator(".install-update")).toBeVisible();
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await expect(check).toBeEnabled();
    expect(
      host.calls.filter((call) => call.method === "update-install"),
      `Width ${width}`,
    ).toHaveLength(0);
    host.updateResult = "current";
    await check.click();
    await expect(page.getByRole("status")).toContainText("up to date");
    host.updateResult = "2027.01.02-0";
  }
});

test("An automatic upgrade retires the offer without another network check", async ({
  page,
}) => {
  await page.clock.install();
  const host = await open(page);
  host.updateResult = "2027.01.02-0";
  await navigate(page, "Update");
  await page.getByRole("button", { name: "Check for updates" }).click();
  const install = page.getByRole("button", { name: "Update now" });
  await expect(install).toBeVisible();
  host.update!.state = "installing";
  await page.clock.fastForward(5100);
  await expect(install).toBeHidden();
  await expect(page.getByRole("status")).toContainText("Updating Moon");
  await expect(page.locator(".check-update")).toBeDisabled();
  host.update!.version = host.updateResult;
  host.update!.state = "finishing";
  await page.clock.fastForward(5100);
  await expect(page.getByText("2027.01.02-0", { exact: true })).toBeVisible();
  await expect(install).toBeHidden();
  await navigate(page, "General");
  const calls = () =>
    host.calls.filter((call) => call.method.startsWith("update-"));
  const before = calls().length;
  await page.clock.fastForward(60000);
  expect(calls()).toHaveLength(before);
  expect(
    calls()
      .filter((call) => call.method !== "update-status")
      .map((call) => call.method),
  ).toEqual(["update-check"]);
});

test("Update offers fit both color schemes, narrow windows and large text", async ({
  page,
}) => {
  const host = await open(page);
  host.updateResult = "2027.01.02-0";
  await navigate(page, "Update");
  await page.locator(".check-update").click();
  const install = page.getByRole("button", { name: "Update now" });
  await expect(install).toBeVisible();
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.fonts.ready);
  for (const width of [1100, 740, 681, 370, 320]) {
    await page.setViewportSize({ width, height: width === 740 ? 540 : 780 });
    for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await expect(install).toBeVisible();
      const panel = page.locator(".update-summary");
      expect(
        await panel.evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
      ).toBe(true);
      if (width === 1100 || width === 740 || width === 370)
        await page.screenshot({
          path: `../../target/update-now/offer-${colorScheme}-${width}.png`,
          animations: "disabled",
        });
    }
    const size = await page.addStyleTag({
      content: ":root { font-size: 28px; }",
    });
    expect(
      await page
        .locator(".update-summary, .update-actions, .install-update")
        .evaluateAll((elements) =>
          elements
            .filter((el) => el.scrollWidth > el.clientWidth + 1)
            .map((el) => el.className),
        ),
      `Update controls at ${width}px`,
    ).toEqual([]);
    await size.evaluate((el) => el.remove());
  }
});

test("Update search, retry, and release links work from the keyboard", async ({
  page,
}) => {
  const host = await open(page);
  await page.keyboard.press("Control+f");
  const search = page.getByRole("searchbox", { name: "Find a setting" });
  await search.fill("something missing");
  await expect(page.getByText(/No settings found/)).toBeVisible();
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(search).toBeFocused();
  await search.fill("check for updates");
  await search.press("Enter");
  await expect(page.locator("h1")).toHaveText("Update");
  await expect(page.locator(".savebar")).toBeHidden();
  const check = page.getByRole("button", { name: "Check for updates" });
  const status = page.getByRole("status");
  host.methodErrors["update-check"] = {
    code: "offline",
    message: "Could not verify the latest release.",
    help: "Try again.",
  };
  await check.focus();
  await check.press("Enter");
  await expect(status).toContainText("Could not verify the latest release.");
  await expect(check).toBeFocused();
  delete host.methodErrors["update-check"];
  await check.press("Space");
  await expect(status).toContainText("Moon is up to date");
  await expect(status).not.toContainText("Try again");
  host.updateResult = "held";
  await check.click();
  await expect(status).toContainText("No eligible update");
  await page.getByRole("button", { name: "View release" }).press("Enter");
  await expect
    .poll(() =>
      host.calls
        .filter((call) => call.method === "open-releases")
        .map((call) => call.params),
    )
    .toEqual([{}]);
  expect(saveCalls(host)).toHaveLength(0);
});

test("Update distinguishes an unregistered copy, a failed read, and a newer installation", async ({
  page,
}) => {
  const host = await open(page, {}, { stopped: true });
  host.update = null;
  await navigate(page, "Update");
  await expect(page.getByRole("status")).toContainText(
    "Automatic updates are unavailable",
  );
  await expect(
    page.getByRole("button", { name: "Check for updates" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: "Automatic updates" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "View release" }),
  ).toBeVisible();
  host.methodErrors["update-status"] = {
    code: "missing",
    message: "The updater is missing.",
    help: "Run setup.",
  };
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByRole("status")).toContainText(
    "The updater is missing",
  );
  delete host.methodErrors["update-status"];
  host.update = {
    version: "2026.12.28-2",
    machine: false,
    architecture: "arm64",
    state: "pending",
    next_ms: null,
  };
  await page.getByRole("button", { name: "Retry status" }).click();
  await expect(page.getByText("Current user · arm64 · Stable")).toBeVisible();
  await expect(
    page.getByText(/This Settings window is still on/),
  ).toBeVisible();
  await expect(page.getByText(/desktop unlocked and idle/)).toBeVisible();
  await expect(page.getByText("Next check")).toHaveCount(0);
  host.update.state = "retry";
  host.update.next_ms = Date.now() + 15 * 60_000;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByText(/The last automatic check failed/)).toBeVisible();
  await expect(page.getByText(/^After /)).toBeVisible();
  expect(
    host.calls.some((call) =>
      ["update-check", "open-releases", "save", "start-moon"].includes(
        call.method,
      ),
    ),
  ).toBe(false);
});

test("a first invalid JSON edit can be discarded without any previously valid change", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Advanced");
  await page.getByText("Command aliases", { exact: true }).click();
  await page.getByLabel("Command aliases", { exact: true }).fill("{");
  await expect(
    page.getByRole("button", { name: "Discard", exact: true }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await page
    .getByRole("button", { name: "Discard changes", exact: true })
    .click();
  await page.getByText("Command aliases", { exact: true }).click();
  await expect(page.getByLabel("Command aliases", { exact: true })).toHaveValue(
    "{}",
  );
  await expect(
    page.getByRole("button", { name: "Discard", exact: true }),
  ).toBeDisabled();
  expect(saveCalls(host)).toHaveLength(0);
});

test("conflict reload requires confirmation and replaces the draft only after acceptance", async ({
  page,
}) => {
  const host = await open(page);
  host.error = {
    code: "conflict",
    message: "The configuration changed after these settings were opened.",
    help: "Reload settings before saving.",
  };
  await change(page, "Inner gap", "28");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(host.error.message);
  host.config = {
    ...structuredClone(defaults),
    gaps: { inner: 48, outer: 32 },
  };
  await page.getByRole("button", { name: "Reload", exact: true }).click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  expect(host.calls.filter((call) => call.method === "load")).toHaveLength(1);
  await page.getByRole("button", { name: "Reload", exact: true }).click();
  await page
    .getByRole("button", { name: "Reload settings", exact: true })
    .click();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("48");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  expect(host.calls.filter((call) => call.method === "load")).toHaveLength(2);
});

test("workspace animation can be disabled without changing window layouts", async ({
  page,
}) => {
  const host = await open(page);
  const setting = page.getByRole("switch", {
    name: "Slide between workspaces",
    exact: true,
  });
  await expect(setting).toBeChecked();
  await setting.uncheck();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["workspace-animation"], value: false },
  ]);
});

test("reload keeps the draft inert until the requested file has arrived", async ({
  page,
}) => {
  const host = await open(page);
  let release!: () => void;
  await change(page, "Inner gap", "28");
  host.loadGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.getByRole("button", { name: "Reload", exact: true }).click();
  await page
    .getByRole("button", { name: "Reload settings", exact: true })
    .click();
  await expect(page.locator(".page")).toHaveAttribute("inert", "");
  await expect(
    page.getByRole("button", { name: "Reload", exact: true }),
  ).toBeDisabled();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  release();
  await expect(page.locator(".page")).not.toHaveAttribute("inert", "");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue(
    String(defaults.gaps.inner),
  );
});

test("polish: confirmation owns shortcuts and repeated close requests", async ({
  page,
}) => {
  const host = await open(page);
  const field = page.getByLabel("Inner gap", { exact: true });
  await field.fill("28");
  const close = () =>
    page.evaluate(() =>
      (
        window as unknown as { moonCloseRequested(): void }
      ).moonCloseRequested(),
    );
  await close();
  const cancel = page.getByRole("button", { name: "Cancel", exact: true });
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Control+s");
  await page.keyboard.press("Control+f");
  expect(saveCalls(host)).toHaveLength(0);
  await expect(cancel).toBeFocused();
  await close();
  await expect(page.getByRole("dialog")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(field).toBeFocused();
  expect(host.calls.filter((call) => call.method === "close")).toHaveLength(0);
});

test("polish: save failure receives focus after the editor becomes available", async ({
  page,
}) => {
  const host = await open(page);
  host.error = {
    code: "conflict",
    message: "Another editor changed this file.",
    help: "Reload before saving.",
  };
  await change(page, "Inner gap", "28");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(host.error.message);
  await expect(page.getByRole("alert")).toBeFocused();
  await navigate(page, "Appearance");
  await expect(page.getByRole("alert")).toContainText(host.error.message);
});

test("polish: review errors returns to an invalid field with its explanation", async ({
  page,
}) => {
  await open(page);
  await page.getByLabel("Inner gap", { exact: true }).fill("");
  await navigate(page, "Appearance");
  await page
    .getByRole("button", { name: "Review errors", exact: true })
    .click();
  const field = page.getByLabel("Inner gap", { exact: true });
  await expect(field).toBeFocused();
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await expect(field).toHaveValue("");
  expect(
    await field.evaluate(
      (node) =>
        document.getElementById(node.getAttribute("aria-describedby")!)
          ?.textContent,
    ),
  ).toMatch(/fill|value|number/i);
  await field.fill("28");
  await expect(
    page.getByRole("button", { name: "Review errors", exact: true }),
  ).toHaveCount(0);
});

test("polish: resetting a section clears its invalid draft fields", async ({
  page,
}) => {
  await open(page);
  await navigate(page, "Appearance");
  await page.getByLabel("Border width", { exact: true }).fill("");
  await page
    .getByRole("button", { name: "Reset borders", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Restore defaults", exact: true })
    .click();
  await expect(page.getByLabel("Border width", { exact: true })).toHaveValue(
    String(defaults.borders.width),
  );
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeEnabled();
});

test("restoring bar defaults before editing a single field keeps other values inherited", async ({
  page,
}) => {
  const host = await open(page, { bar: { ...defaults.bar, height: 60 } });
  await navigate(page, "Appearance");
  await page.getByRole("button", { name: "Reset bar appearance" }).click();
  await page.getByRole("button", { name: "Restore defaults" }).click();
  await change(page, "Height", "60");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "reset", path: ["bar"] },
    { op: "set", path: ["bar", "height"], value: 60 },
  ]);
});

test("valid decimal appearance and weather settings can be saved", async ({
  page,
}) => {
  const host = await open(page, {
    weather: { latitude: 0, longitude: 0, "interval-seconds": 900 },
  });
  await navigate(page, "Appearance");
  await change(page, "Text size", "13.2");
  await change(page, "Opacity", "0.99");
  await navigate(page, "Bar");
  await page
    .getByText("Coordinates and update interval", { exact: true })
    .click();
  await change(page, "Latitude", "33.123456");
  await change(page, "Update interval", "100000");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["bar", "font-size"], value: 13.2 },
    { op: "set", path: ["bar", "opacity"], value: 0.99 },
    { op: "set", path: ["weather", "latitude"], value: 33.123456 },
    { op: "set", path: ["weather", "interval-seconds"], value: 100000 },
  ]);
});

test("polish: JSON review reveals the invalid editor and its message", async ({
  page,
}) => {
  await open(page);
  await navigate(page, "Advanced");
  await page.getByText("Command aliases", { exact: true }).click();
  await page.getByLabel("Command aliases", { exact: true }).fill("{");
  await navigate(page, "General");
  await page
    .getByRole("button", { name: "Review errors", exact: true })
    .click();
  const input = page.getByLabel("Command aliases", { exact: true });
  await expect(input).toBeFocused();
  await expect(input).toHaveAttribute("aria-invalid", "true");
  await expect(
    page.getByText(
      "Enter valid JSON. This field has not been added to your changes.",
      { exact: true },
    ),
  ).toBeVisible();
});

test("polish: keyboard save returns focus to the edited field", async ({
  page,
}) => {
  const host = await open(page);
  host.config = {
    ...structuredClone(defaults),
    gaps: { inner: 28, outer: 32 },
  };
  const field = page.getByLabel("Inner gap", { exact: true });
  await field.fill("28");
  await page.keyboard.press("Control+s");
  await expect(
    page.getByText("All changes saved", { exact: true }),
  ).toBeVisible();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue("28");
});

test("polish: preview shows both gradient colors and follows system theme changes", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "light" });
  await open(page);
  await navigate(page, "Appearance");
  await page.getByLabel("Focused color", { exact: true }).fill("#123456");
  await page.getByLabel("Gradient end", { exact: true }).fill("#abcdef");
  const window = page.locator(".mini-window").first();
  await expect(window).toHaveCSS(
    "background-image",
    /rgb\(18, 52, 86\).*rgb\(171, 205, 239\)/,
  );
  const system = page
    .getByRole("group", { name: "Desktop theme" })
    .getByRole("button", { name: "System", exact: true });
  await system.click();
  await expect(system).toBeFocused();
  const light = await window.evaluate(
    (node) => getComputedStyle(node).backgroundImage,
  );
  await page.emulateMedia({ colorScheme: "dark" });
  await expect
    .poll(() =>
      window.evaluate((node) => getComputedStyle(node).backgroundImage),
    )
    .not.toBe(light);
  await expect(system).toHaveAttribute("aria-pressed", "true");
});

for (const width of [320, 370, 740]) {
  test(`polish: all pages and save actions fit a ${width}px window`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: width === 740 ? 540 : 720 });
    await open(page);
    for (const name of [
      "General",
      "Appearance",
      "Bar",
      "Workspaces",
      "Shortcuts",
      "Rules",
      "Advanced",
      "Update",
      "About",
    ]) {
      await navigate(page, name);
      const layout = await page.evaluate(() => {
        const scroll = document.querySelector<HTMLElement>(".scroll")!;
        const buttons = Array.from(
          document.querySelectorAll<HTMLElement>(".savebar button"),
        );
        return {
          bodyOverflow: document.documentElement.scrollWidth > innerWidth,
          pageOverflow: scroll.scrollWidth > scroll.clientWidth,
          navigationFits: Array.from(
            document.querySelectorAll<HTMLElement>(".nav button"),
          ).every((button) => button.scrollWidth <= button.clientWidth),
          actionsAligned: buttons.every(
            (button) =>
              Math.abs(
                button.getBoundingClientRect().top -
                  buttons[0]!.getBoundingClientRect().top,
              ) < 1,
          ),
          actionsFit: buttons.every((button) => {
            const r = button.getBoundingClientRect();
            return (
              r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight
            );
          }),
        };
      });
      expect(layout, name).toEqual({
        bodyOverflow: false,
        pageOverflow: false,
        navigationFits: true,
        actionsAligned: true,
        actionsFit: true,
      });
    }
    await navigate(page, "Appearance");
    const captionFits = await page.locator(".preview").evaluate((preview) => {
      const caption = preview
        .querySelector(".preview-caption")!
        .getBoundingClientRect();
      const tiles = preview
        .querySelector(".mini-layout")!
        .getBoundingClientRect();
      const frame = preview.getBoundingClientRect();
      return (
        caption.top >= tiles.bottom &&
        caption.left >= frame.left &&
        caption.right <= frame.right &&
        caption.bottom <= frame.bottom
      );
    });
    expect(captionFits).toBe(true);
    await page.screenshot({
      animations: "disabled",
      path: `../../target/settings-polish/appearance-${width}.png`,
    });
  });
}

for (const colorScheme of ["light", "dark"] as const) {
  test(`polish: ${colorScheme} appearance retains readable controls`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme });
    await open(page);
    await navigate(page, "Appearance");
    await expect(
      page.getByRole("heading", { name: "Desktop theme", exact: true }),
    ).toBeVisible();
    await expect(
      page.getByText(
        "Choose colors for the bar and window borders. Settings follows your Windows appearance.",
      ),
    ).toBeVisible();
    await page.screenshot({
      animations: "disabled",
      path: `../../target/settings-polish/appearance-${colorScheme}.png`,
    });
  });
}

test("polish: high contrast and reduced motion retain operable controls", async ({
  page,
}) => {
  await page.emulateMedia({
    forcedColors: "active",
    reducedMotion: "reduce",
    colorScheme: "dark",
  });
  await open(page);
  await navigate(page, "Appearance");
  await expect(page.locator(".preview")).toBeHidden();
  await expect(page.locator(".page")).toHaveCSS("animation-name", "none");
  const show = page.getByRole("switch", { name: "Show borders", exact: true });
  await show.focus();
  await page.keyboard.press("Space");
  await expect(show).not.toBeChecked();
  await expect(show).toBeFocused();
  await expect(show).toHaveCSS("transition-duration", "0s");
  await page.screenshot({
    animations: "disabled",
    path: "../../target/settings-polish/appearance-high-contrast.png",
  });
});

test("polish: navigating during save does not focus an unrelated field", async ({
  page,
}) => {
  const host = await open(page);
  let release!: () => void;
  host.saveGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.getByLabel("Inner gap", { exact: true }).fill("28");
  await page.keyboard.press("Control+s");
  await expect.poll(() => saveCalls(host).length).toBe(1);
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Appearance", exact: true })
    .click();
  release();
  await expect(
    page.getByRole("heading", { name: "Appearance", exact: true }),
  ).toBeFocused();
});

test("polish: a 200 percent reflow viewport keeps navigation and saving reachable", async ({
  page,
}) => {
  await page.setViewportSize({ width: 370, height: 270 });
  const host = await open(page);
  const gap = page.getByLabel("Inner gap", { exact: true });
  await gap.focus();
  await expect(gap).toBeInViewport();
  await gap.fill("28");
  await page.screenshot({
    animations: "disabled",
    path: "../../target/settings-polish/reflow-200-percent-field.png",
  });
  const save = page.getByRole("button", { name: "Save changes", exact: true });
  await save.focus();
  const bounds = await save.boundingBox();
  expect(bounds).not.toBeNull();
  expect(bounds!.y).toBeGreaterThanOrEqual(0);
  expect(bounds!.y + bounds!.height).toBeLessThanOrEqual(270);
  await page.screenshot({
    animations: "disabled",
    path: "../../target/settings-polish/reflow-200-percent-save.png",
  });
  await page.keyboard.press("Enter");
  await expect.poll(() => saveCalls(host).length).toBe(1);
  for (const name of [
    "Appearance",
    "Workspaces",
    "Shortcuts",
    "Rules",
    "Advanced",
    "Update",
    "About",
    "General",
  ]) {
    const destination = page
      .getByRole("navigation")
      .getByRole("button", { name, exact: true });
    await destination.focus();
    await expect(destination).toBeInViewport();
    await page.keyboard.press("Enter");
    await expect(
      page.getByRole("heading", { name, exact: true }),
    ).toBeFocused();
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBe(true);
  }
});

test("The guide uses live shortcuts and showing it leaves the overlay draft untouched", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Shortcuts" });
  const overlay = page.getByRole("switch", { name: "Show shortcut overlay" });
  await expect(overlay).not.toBeChecked();
  await overlay.check();
  await page.getByRole("button", { name: "Show or hide guide" }).click();
  await expect
    .poll(() => host.calls.find((c) => c.method === "desktop-action")?.params)
    .toEqual({
      generation: host.desktop.generation,
      revision: host.desktop.revision,
      action: "shortcut-guide",
    });
  expect(saveCalls(host)).toHaveLength(0);
  await navigate(page, "General");
  await navigate(page, "Shortcuts");
  await expect(overlay).toBeChecked();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["shortcut-overlay"], value: true },
  ]);
});

test("The overlay can be configured while Moon is stopped", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Shortcuts", stopped: true });
  const guide = page.getByRole("button", { name: "Show or hide guide" });
  const overlay = page.getByRole("switch", { name: "Show shortcut overlay" });
  await expect(guide).toBeDisabled();
  await overlay.check();
  host.stopped = false;
  await page.getByRole("button", { name: "Refresh current shortcuts" }).click();
  await expect(guide).toBeEnabled();
  await expect(overlay).toBeChecked();
  host.stopped = true;
  await page.getByRole("button", { name: "Refresh current shortcuts" }).click();
  await expect(guide).toBeDisabled();
  await expect(overlay).toBeChecked();
});

test("live help: typed launch searches the active mode without changing saved bindings", async ({
  page,
}) => {
  const host = await open(
    page,
    {},
    {
      startPage: "Shortcuts",
      shortcuts: {
        hook_enabled: true,
        mode: "resize",
        paused: false,
        emergency: "ctrl+alt+shift+f12",
        bindings: [
          { chord: "alt+h", commands: ["resize width -2%"] },
          { chord: "escape", commands: ["mode default"] },
          { chord: "alt+x", commands: ["shell custom-tool --flag"] },
        ],
      },
    },
  );
  await expect(page.getByText(/Mode: resize/)).toBeVisible();
  const live = page.getByRole("list", { name: "Available shortcuts" });
  await expect(live).toContainText("Change window width by -2%");
  await expect(live).toContainText("shell custom-tool --flag");
  await page.keyboard.press("Control+f");
  const search = page.getByRole("searchbox", { name: "Find a shortcut" });
  await expect(search).toBeFocused();
  await search.fill("width");
  await expect(live.getByRole("listitem")).toHaveCount(1);
  await search.fill("no-such-action");
  await expect(
    page.getByText(
      "No current shortcuts match. Try a key, action, or workspace name.",
    ),
  ).toBeVisible();
  expect(saveCalls(host)).toHaveLength(0);
  expect((await readyNotifications(page))[0]?.heading).toBe("Shortcuts");
  await search.fill("");
  await page.screenshot({
    path: "../../target/settings-polish/live-shortcuts.png",
    animations: "disabled",
  });
});

test("live help: invalid saved configuration keeps searchable recovery help available", async ({
  page,
}) => {
  const host = await open(
    page,
    {},
    {
      startPage: "Shortcuts",
      loadError: {
        code: "syntax",
        message: "Invalid TOML on line 2.",
        help: "Correct the saved file.",
      },
    },
  );
  await expect(
    page.getByText(
      "Saved settings could not be opened. Current shortcut help remains available.",
    ),
  ).toBeVisible();
  await expect(
    page.getByRole("list", { name: "Available shortcuts" }),
  ).toContainText("Focus the left window");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toHaveCount(0);
  await page.keyboard.press("Control+f");
  await expect(
    page.getByRole("searchbox", { name: "Find a shortcut" }),
  ).toBeFocused();
  await page.keyboard.press("Control+s");
  expect(saveCalls(host)).toHaveLength(0);
  host.loadError = undefined;
  await page.getByRole("button", { name: "Try settings again" }).click();
  await expect(
    page.getByRole("navigation", { name: "Settings pages" }),
  ).toBeVisible();
  expect(await readyNotifications(page)).toHaveLength(1);
});

test("live help: refresh reflects paused mode and reconnects without discarding a draft", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "28");
  await navigate(page, "Shortcuts");
  host.shortcuts = {
    hook_enabled: true,
    mode: "default",
    paused: true,
    emergency: "ctrl+alt+shift+f12",
    bindings: [{ chord: "alt+shift+p", commands: ["pause"] }],
  };
  await page.getByRole("button", { name: "Refresh current shortcuts" }).click();
  await expect(
    page.getByText(/Moon is paused; only the available recovery/),
  ).toBeVisible();
  await expect(
    page
      .getByRole("list", { name: "Available shortcuts" })
      .getByRole("listitem"),
  ).toHaveCount(1);
  host.shortcutsError = {
    code: "offline",
    message: "Moon is stopped.",
    help: "Start it and refresh.",
  };
  await page.getByRole("button", { name: "Refresh current shortcuts" }).click();
  await expect(
    page.getByText(
      "Current shortcuts are unavailable. Start Moon, then refresh this list.",
      { exact: false },
    ),
  ).toBeVisible();
  await expect(
    page.getByRole("list", { name: "Available shortcuts" }),
  ).toHaveCount(0);
  host.shortcutsError = undefined;
  await page.getByRole("button", { name: "Refresh current shortcuts" }).click();
  await expect(
    page.getByRole("list", { name: "Available shortcuts" }),
  ).toBeVisible();
  await navigate(page, "General");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeEnabled();
});

test("live help: a mode with no enabled bindings explains its recovery control", async ({
  page,
}) => {
  await open(
    page,
    {},
    {
      startPage: "Shortcuts",
      shortcuts: {
        hook_enabled: true,
        mode: "quiet",
        paused: false,
        emergency: "ctrl+alt+shift+f12",
        bindings: [],
      },
    },
  );
  await expect(
    page.getByText(
      "No shortcuts are active in this mode. The recovery shortcut above is always available.",
    ),
  ).toBeVisible();
  await expect(
    page.locator("kbd").filter({ hasText: "Ctrl + Alt + Shift + F12" }),
  ).toBeVisible();
});

test("workspace overview reports current assignments and refreshes without editing them", async ({
  page,
}) => {
  const host = await open(page);
  await expect(
    page.getByText("4 managed windows", { exact: true }),
  ).toBeVisible();
  await expect(page.locator(".workspace-summary")).toHaveText(
    "1: 2 windows · active workspace2: 2 windows",
  );
  await page.screenshot({
    path: "../../target/settings-polish/general-overview.png",
    animations: "disabled",
  });
  host.overview = {
    managed_windows: 1,
    active_workspace: "Research",
    workspaces: [{ name: "Research", windows: 1, active: true }],
  };
  await page
    .getByRole("button", { name: "Refresh workspace overview" })
    .click();
  await expect(
    page.getByText("1 managed window", { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText("Current workspace: Research", { exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Workspace settings", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Workspaces", exact: true }),
  ).toBeVisible();
  expect(saveCalls(host)).toHaveLength(0);
});

test("draft undo restores the previous preview and reset without writing a file", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Appearance");
  const themes = page.getByRole("group", { name: "Desktop theme" });
  const preview = page.locator(".mini-window").first();
  const dark = await preview.evaluate(
    (node) => getComputedStyle(node).backgroundImage,
  );
  await themes.getByRole("button", { name: "Light", exact: true }).click();
  await expect(preview).not.toHaveCSS("background-image", dark);
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(
    themes.getByRole("button", { name: "Dark", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await expect(preview).toHaveCSS("background-image", dark);
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Undo last change" }),
  ).toBeDisabled();
  await change(page, "Border width", "6");
  await page
    .getByRole("button", { name: "Reset borders", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Restore defaults", exact: true })
    .click();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(page.getByLabel("Border width", { exact: true })).toHaveValue(
    "6",
  );
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["borders", "width"], value: 6 },
  ]);
});

test("saved state persists through navigation and rechecks application without changing a new draft", async ({
  page,
}) => {
  const host = await open(page);
  host.application = {
    state: "failed",
    message:
      "Saved and loaded by Moon. Latest Moon error: Monitor Office is unavailable.",
  };
  await change(page, "Inner gap", "28");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.locator(".application-state")).toContainText(
    "Monitor Office is unavailable.",
  );
  await navigate(page, "Appearance");
  await expect(page.locator(".application-state")).toContainText(
    "Monitor Office is unavailable.",
  );
  await change(page, "Border width", "6");
  host.application = {
    state: "loaded",
    message: "Saved and loaded by Moon.",
  };
  await page
    .getByRole("button", { name: "Check desktop", exact: true })
    .click();
  await expect(page.locator(".application-state")).toHaveText(
    "Saved and loaded by Moon.",
  );
  await expect(page.getByLabel("Border width", { exact: true })).toHaveValue(
    "6",
  );
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeEnabled();
  expect(saveCalls(host)).toHaveLength(1);
  expect(
    host.calls
      .filter((call) => call.method === "application-status")
      .every((call) => call.params.expected_source === "# saved fixture\n"),
  ).toBe(true);
});

test("draft undo restores an invalid field and leaves native text Undo available", async ({
  page,
}) => {
  await open(page);
  await page.getByLabel("Inner gap", { exact: true }).fill("");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveAttribute(
    "aria-invalid",
    "true",
  );
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue(
    String(defaults.gaps.inner),
  );
  await expect(
    page.getByRole("button", { name: "Review errors", exact: true }),
  ).toHaveCount(0);
  await navigate(page, "Advanced");
  await page.getByText("Command aliases", { exact: true }).click();
  await page.getByLabel("Command aliases", { exact: true }).fill("{");
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(
    page.getByRole("button", { name: "Review errors", exact: true }),
  ).toHaveCount(0);
  await navigate(page, "Shortcuts");
  const field = page.getByRole("searchbox", { name: "Find a shortcut" });
  await field.focus();
  await field.pressSequentially("workspace");
  await field.press("Control+z");
  await expect(field).not.toHaveValue("workspace");
  await expect(field).toBeFocused();
});

test("current desktop help refreshes on page return and native activation while retaining a draft", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "28");
  await navigate(page, "Shortcuts");
  await expect(page.getByText(/Mode: default/)).toBeVisible();
  await navigate(page, "Appearance");
  host.shortcuts = {
    hook_enabled: true,
    mode: "resize",
    paused: false,
    emergency: "ctrl+alt+shift+f12",
    bindings: [{ chord: "alt+l", commands: ["resize width +2%"] }],
  };
  await navigate(page, "Shortcuts");
  await expect(page.getByText(/Mode: resize/)).toBeVisible();
  host.shortcuts = {
    hook_enabled: true,
    mode: "default",
    paused: true,
    emergency: "ctrl+alt+shift+f12",
    bindings: [{ chord: "alt+shift+p", commands: ["pause"] }],
  };
  await page.evaluate(() =>
    (window as unknown as { moonActivated(): void }).moonActivated(),
  );
  await expect(
    page.getByText(/Moon is paused; only the available recovery/),
  ).toBeVisible();
  host.overview = {
    managed_windows: 1,
    active_workspace: "Writing",
    workspaces: [{ name: "Writing", windows: 1, active: true }],
  };
  await navigate(page, "General");
  await expect(
    page.getByText("Current workspace: Writing", { exact: true }),
  ).toBeVisible();
  host.overview = {
    managed_windows: 2,
    active_workspace: "Research",
    workspaces: [{ name: "Research", windows: 2, active: true }],
  };
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(
    page.getByText("Current workspace: Research", { exact: true }),
  ).toBeVisible();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  expect(saveCalls(host)).toHaveLength(0);
});

test("live help: disabled configured hooks remain descriptive and recovery remains discoverable", async ({
  page,
}) => {
  await open(
    page,
    {},
    {
      startPage: "Shortcuts",
      shortcuts: {
        hook_enabled: false,
        mode: "default",
        paused: false,
        emergency: "ctrl+alt+shift+f12",
        bindings: [
          { chord: "alt+h", commands: ["focus left"] },
          { chord: "alt+r", commands: ["restore"] },
        ],
      },
    },
  );
  await expect(
    page.getByRole("heading", { name: "Configured shortcuts", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText(/Configured shortcuts are disabled for this Moon session/),
  ).toBeVisible();
  await expect(
    page.getByRole("list", { name: "Available shortcuts" }),
  ).toHaveCount(0);
  const configured = page.getByRole("list", {
    name: "Configured shortcuts (inactive)",
    exact: true,
  });
  await expect(configured).toContainText("Focus the left window");
  await expect(configured).toContainText(
    "Restore original window positions and stop Moon",
  );
  await expect(
    page.locator("kbd").filter({ hasText: "Ctrl + Alt + Shift + F12" }),
  ).toBeVisible();
});

test("merged draft undo retains a parent reset after undoing its later child edit", async ({
  page,
}) => {
  const host = await open(page, { bar: { ...defaults.bar, height: 60 } });
  await navigate(page, "Appearance");
  await page
    .getByRole("button", { name: "Reset bar appearance", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Restore defaults", exact: true })
    .click();
  await change(page, "Height", "60");
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(page.getByLabel("Height", { exact: true })).toHaveValue(
    String(defaults.bar.height),
  );
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "reset", path: ["bar"] },
  ]);
});

test("Overview search uses exact guarded string identities and Escape clears the filter", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("project notes");
  await expect(
    page.getByRole("button", {
      name: "Activate Research browser",
      exact: true,
    }),
  ).toHaveCount(0);
  await search.press("Enter");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(1);
  expect(host.calls.find((c) => c.method === "window-action")!.params).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    target: {
      id: "9007199254740993",
      process_id: "4000",
      process_birth: "134391583249052813",
    },
    action: { type: "focus" },
  });
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(
    page.getByRole("button", {
      name: "Activate Research browser",
      exact: true,
    }),
  ).toBeVisible();
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Window options distinguish original placement from current matches and later changes", async ({
  page,
}) => {
  const host = await open(page);
  const [editor, browser, second] = host.desktop.windows;
  Object.assign(editor!, {
    placement: {
      initial_workspace: 4,
      initial_floating: true,
      workspace_source: "rule",
      workspace_rule: 1,
      mode_source: "rule",
      mode_rule: 7,
      workspace_change: "workspace-removed",
      mode_change: "manual",
    },
  });
  browser!.state.floating = true;
  Object.assign(browser!, {
    placement: {
      initial_workspace: 2,
      initial_floating: false,
      workspace_source: "app-history",
      workspace_rule: null,
      mode_source: "tiled",
      mode_rule: null,
      workspace_change: "manual",
      mode_change: "placement-refused",
    },
  });
  Object.assign(second!, {
    placement: {
      initial_workspace: null,
      initial_floating: null,
      workspace_source: "unknown",
      workspace_rule: null,
      mode_source: "unknown",
      mode_rule: null,
      workspace_change: null,
      mode_change: "dialog",
    },
  });
  await navigate(page, "Overview");
  const dialog = page.getByRole("dialog");
  const show = async (title: string) => {
    await page
      .getByRole("button", { name: `Options for ${title}`, exact: true })
      .click();
    await dialog.getByText("Why this window is here", { exact: true }).click();
  };
  await show("Project notes");
  await expect(dialog).toContainText("Original workspace · position 4");
  await expect(dialog).toContainText("Rule 1 assigned this window");
  await expect(dialog).toContainText("Rule 7 set this behavior");
  await expect(dialog).toContainText("Original layout · Floating");
  await expect(dialog).toContainText("previous workspace was removed");
  await expect(dialog).toContainText("A command set the window to tile");
  await page.screenshot({
    path: "../../target/settings-polish/placement-history.png",
    animations: "disabled",
  });
  await dialog
    .getByText("Rules matching this window now", { exact: true })
    .click();
  await expect(dialog).toContainText("Rule 3: move-to-workspace 1");
  await page.keyboard.press("Escape");
  await show("Research browser");
  await expect(dialog).toContainText("remembered this app’s last workspace");
  await expect(dialog).toContainText("A move command changed the workspace");
  await expect(dialog).toContainText("repeatedly failed to fit its tile");
  await page.keyboard.press("Escape");
  await show("Second project");
  await expect(dialog).toContainText("no record");
  await expect(dialog).toContainText("later recognized an application dialog");
  await expect(dialog.locator(".placement-history")).not.toContainText("Rule");
  expect(
    host.calls.filter((c) => ["save", "window-action"].includes(c.method)),
  ).toHaveLength(0);
});

test("Window options distinguish a newly launched app from a reused window", async ({
  page,
}) => {
  const host = await open(page);
  Object.assign(host.desktop.windows[0], {
    placement: {
      initial_workspace: 2,
      initial_floating: false,
      workspace_source: "workspace-launch",
      workspace_rule: null,
      mode_source: "tiled",
      mode_rule: null,
      workspace_change: "workspace-launch",
      mode_change: null,
    },
  });
  await navigate(page, "Overview");
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  const dialog = page.getByRole("dialog");
  await dialog.getByText("Why this window is here", { exact: true }).click();
  await expect(dialog).toContainText("reserved a place for this app");
  await expect(dialog).toContainText("brought this existing window here");
});

test("Window options and internal drag use the same guarded workspace move", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  await page.getByText("Why this window is here", { exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("no record");
  await page
    .getByRole("combobox", { name: "Move Code to workspace" })
    .selectOption("3");
  await page.getByRole("button", { name: "Move window", exact: true }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(1);
  await expect(
    page.getByRole("button", {
      name: "Options for Project notes",
      exact: true,
    }),
  ).toBeFocused();
  expect(
    host.calls.find((c) => c.method === "window-action")!.params.action,
  ).toEqual({ type: "move-to-workspace", workspace: "3", follow: false });
  await page
    .getByRole("button", { name: "Move Research browser", exact: true })
    .dragTo(
      page.locator(
        '.workspace-card[data-workspace="2"] .workspace-card-heading',
      ),
    );
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(2);
  expect(
    host.calls.filter((c) => c.method === "window-action")[1]!.params.action,
  ).toEqual({ type: "move-to-workspace", workspace: "2", follow: false });
  const external = await page.evaluateHandle(() => new DataTransfer());
  await external.evaluate((t) =>
    t.setData("application/x-moon-window", "9007199254740993"),
  );
  await page
    .locator('.workspace-card[data-workspace="3"]')
    .dispatchEvent("drop", { dataTransfer: external });
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    2,
  );
});

test("A stale desktop action reports the failure and refreshes without replay", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  host.methodErrors["window-action"] = {
    code: "stale",
    message: "The desktop changed. Refresh and try again.",
    help: "No window was changed.",
  };
  await page
    .getByRole("button", { name: "Activate Project notes", exact: true })
    .click();
  await expect(page.getByRole("alert")).toContainText("The desktop changed");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "desktop").length)
    .toBeGreaterThan(1);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    1,
  );
});

test("Layout Undo preserves the independent Settings draft", async ({
  page,
}) => {
  const host = await open(page);
  await page
    .getByRole("spinbutton", { name: "Inner gap", exact: true })
    .fill("29");
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await page.getByRole("button", { name: "Undo layout", exact: true }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "layout-undo").length)
    .toBe(1);
  await expect(
    page.getByRole("button", { name: "Undo layout", exact: true }),
  ).toBeFocused();
  expect(host.calls.find((c) => c.method === "layout-undo")!.params).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
  });
  await page.getByRole("button", { name: "General", exact: true }).click();
  await expect(
    page.getByRole("spinbutton", { name: "Inner gap", exact: true }),
  ).toHaveValue("29");
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeEnabled();
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Redo uses the refreshed layout revision and stays independent of draft Undo", async ({
  page,
}) => {
  const host = await open(page);
  await page
    .getByRole("spinbutton", { name: "Inner gap", exact: true })
    .fill("29");
  await navigate(page, "Overview");
  const redo = page.getByRole("button", { name: "Redo layout", exact: true });
  await expect(redo).toBeDisabled();
  host.desktop.undo.redo_label = "Resize window";
  host.desktop.revision = "12345678901234567891";
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await expect(redo).toBeEnabled();
  await expect(redo).toHaveAttribute("title", "Resize window");
  const undo = page.getByRole("button", { name: "Undo layout", exact: true });
  const undoRect = await undo.boundingBox();
  const redoRect = await redo.boundingBox();
  expect(redoRect!.y).toBe(undoRect!.y);
  expect(redoRect!.x - undoRect!.x - undoRect!.width).toBeGreaterThanOrEqual(8);
  await redo.press("Enter");
  await expect
    .poll(() =>
      host.calls.filter((c) => c.method === "layout-redo").map((c) => c.params),
    )
    .toEqual([
      { generation: host.desktop.generation, revision: host.desktop.revision },
    ]);
  await expect(redo).toBeFocused();
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
  await navigate(page, "General");
  await expect(
    page.getByRole("spinbutton", { name: "Inner gap", exact: true }),
  ).toHaveValue("29");
  await navigate(page, "Shortcuts");
  await page.getByRole("button", { name: "Add shortcut" }).click();
  await page.getByLabel("Shortcut action").selectOption("redo");
  await expect(
    page.getByLabel("Commands", { exact: true }).first(),
  ).toHaveValue("redo");
});

test("Rule creation after a workspace rename requires a destination from the draft", async ({
  page,
}) => {
  const host = await open(page, {
    workspaces: [{ name: "1" }, { name: "2" }],
    "workspace-launch": [{ workspace: "1", apps: ["C:\\Apps\\Code.exe"] }],
  });
  await navigate(page, "Workspaces");
  await page
    .locator(".list-card")
    .first()
    .getByRole("textbox", { name: "Name", exact: true })
    .fill("Studio");
  await navigate(page, "Overview");
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await page.getByRole("button", { name: "Create app rule" }).click();
  const add = page.getByRole("button", { name: "Add rule to draft" });
  await expect(add).toBeDisabled();
  const action = page.getByLabel("Rule behavior");
  await action.selectOption("pin");
  await expect(add).toBeEnabled();
  await action.selectOption("workspace");
  await expect(add).toBeDisabled();
  await page.getByLabel("Rule workspace").selectOption("Studio");
  await add.click();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual(
    expect.arrayContaining([
      {
        op: "set",
        path: ["workspace-launch"],
        value: [{ workspace: "Studio", apps: ["C:\\Apps\\Code.exe"] }],
      },
      {
        op: "set",
        path: ["rules"],
        value: [
          {
            matches: [{ process: { equals: "Code" } }],
            commands: ['move-to-workspace "Studio"'],
          },
        ],
      },
    ]),
  );
});

test("Rule creation previews current matches and stages one undoable personal rule", async ({
  page,
}) => {
  const host = await open(
    page,
    { rules: [personalRule] },
    { startPage: "Overview" },
  );
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  await page
    .getByText("Rules matching this window now", { exact: true })
    .click();
  await expect(page.getByRole("dialog")).toContainText("not the history");
  await page
    .getByRole("button", { name: "Create app rule", exact: true })
    .click();
  await expect(
    page
      .getByRole("status")
      .filter({ hasText: "2 managed windows currently match" }),
  ).toBeVisible();
  await page
    .getByRole("combobox", { name: "Rule workspace" })
    .selectOption("2");
  await page.getByRole("button", { name: "Add rule to draft" }).click();
  await expect(
    page.getByText("2 personal rules", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(
    page.getByText("1 personal rule", { exact: true }),
  ).toBeVisible();
  expect(
    host.calls.filter((c) => ["save", "window-action"].includes(c.method)),
  ).toHaveLength(0);
});

test("Profiles use source tokens, apply to draft, rename and confirm removal", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "Workspaces", exact: true }).click();
  const builtIn = page
    .locator(".library-card")
    .filter({ hasText: "Moon Default" });
  await expect(
    builtIn.getByRole("button", { name: "Apply Moon Default" }),
  ).toBeEnabled();
  await expect(builtIn).toContainText("10 workspaces · included with Moon");
  await expect(builtIn.getByRole("button", { name: "Remove" })).toHaveCount(0);
  await page.getByRole("button", { name: "Save this setup" }).click();
  await page.getByRole("textbox", { name: "Saved item name" }).fill("Desk");
  await page.getByRole("button", { name: "Save to library" }).click();
  await expect(page.getByRole("button", { name: "Apply Desk" })).toBeEnabled();
  expect(
    host.calls.find((c) => c.method === "library-save")!.params,
  ).toMatchObject({
    expected_source: "library-v1",
    kind: "profile",
    name: "Desk",
    replace: false,
    config: { theme: "dark" },
  });
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeDisabled();
  await page.getByRole("button", { name: "Apply Desk" }).click();
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeDisabled();
  await page
    .locator(".library-card")
    .filter({ hasText: "Desk" })
    .getByRole("button", { name: "Rename", exact: true })
    .click();
  await page.getByRole("textbox", { name: "Saved item name" }).fill("Laptop");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Rename", exact: true })
    .click();
  await expect(
    page.getByRole("button", { name: "Apply Laptop" }),
  ).toBeVisible();
  await page
    .locator(".library-card")
    .filter({ hasText: "Laptop" })
    .getByRole("button", { name: "Remove", exact: true })
    .click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(host.calls.filter((c) => c.method === "library-delete")).toHaveLength(
    0,
  );
  await page
    .locator(".library-card")
    .filter({ hasText: "Laptop" })
    .getByRole("button", { name: "Remove", exact: true })
    .click();
  await page.getByRole("button", { name: "Remove saved item" }).click();
  await expect(page.getByRole("button", { name: "Apply Laptop" })).toHaveCount(
    0,
  );
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Curated themes keep preview and change only an undoable draft", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  for (const name of ["Linen", "Slate", "Forest"])
    await expect(
      page.getByRole("button", { name: `Apply ${name}`, exact: true }),
    ).toBeVisible();
  await expect(
    page
      .locator(".library-card")
      .getByRole("button", { name: "Remove", exact: true }),
  ).toHaveCount(0);
  await page.getByRole("button", { name: "Apply Forest" }).click();
  await expect(
    page.getByRole("button", { name: "Light", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".preview")).toBeVisible();
  await page.getByRole("button", { name: "Undo last change" }).click();
  await expect(
    page.getByRole("button", { name: "Dark", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeDisabled();
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Theme import and clipboard export stay local and require overwrite confirmation", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  await page
    .locator(".library-card")
    .filter({ has: page.getByRole("heading", { name: "Linen", exact: true }) })
    .getByRole("button", { name: "Copy data", exact: true })
    .click();
  const exported = await page
    .getByRole("textbox", { name: "Exported Moon data" })
    .inputValue();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Copy data" })
    .click();
  await expect
    .poll(() =>
      host.calls.some(
        (c) => c.method === "clipboard-copy" && c.params.text === exported,
      ),
    )
    .toBe(true);
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Paste theme data", exact: true })
    .click();
  await page
    .getByRole("textbox", { name: "Moon import data" })
    .fill("not json");
  await expect(
    page.getByRole("button", { name: "Import to library" }),
  ).toBeDisabled();
  const document = {
    version: 1,
    kind: "theme",
    name: "Evening",
    values: { theme: "dark" },
  };
  await page
    .getByRole("textbox", { name: "Moon import data" })
    .fill(JSON.stringify(document));
  await page.getByRole("button", { name: "Import to library" }).click();
  await expect(
    page.getByRole("button", { name: "Apply Evening" }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Paste theme data", exact: true })
    .click();
  await page
    .getByRole("textbox", { name: "Moon import data" })
    .fill(JSON.stringify(document));
  await expect(
    page.getByRole("button", { name: "Import to library" }),
  ).toBeDisabled();
  await page
    .getByRole("checkbox", { name: "Replace the saved item with this name" })
    .check();
  await page.getByRole("button", { name: "Import to library" }).click();
  expect(
    host.calls.filter((c) => c.method === "library-import").at(-1)!.params
      .replace,
  ).toBe(true);
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Library conflicts retain input and never claim a profile was saved", async ({
  page,
}) => {
  const host = await open(page);
  host.methodErrors["library-save"] = {
    code: "conflict",
    message: "The library changed. Refresh it before saving again.",
    help: "Your settings have not changed.",
  };
  await page.getByRole("button", { name: "Workspaces", exact: true }).click();
  await page.getByRole("button", { name: "Save this setup" }).click();
  await page.getByRole("textbox", { name: "Saved item name" }).fill("Desk");
  await page.getByRole("button", { name: "Save to library" }).click();
  await expect(page.getByRole("dialog").getByRole("alert")).toContainText(
    "library changed",
  );
  await expect(
    page.getByRole("textbox", { name: "Saved item name" }),
  ).toHaveValue("Desk");
  await expect(
    page.getByRole("button", { name: "Save to library" }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByRole("button", { name: "Apply Desk" })).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeDisabled();
});

test("Recovery uses typed guarded actions with an explicit stop confirmation", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "About", exact: true }).click();
  await page.getByRole("button", { name: "Pause Moon", exact: true }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "desktop-action").length)
    .toBe(1);
  expect(host.calls.find((c) => c.method === "desktop-action")!.params).toEqual(
    {
      generation: host.desktop.generation,
      revision: host.desktop.revision,
      action: "pause",
    },
  );
  await page
    .getByRole("button", { name: "Restore windows and stop", exact: true })
    .click();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(host.calls.filter((c) => c.method === "desktop-action")).toHaveLength(
    1,
  );
  await page
    .getByRole("button", { name: "Restore windows and stop", exact: true })
    .click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Restore windows and stop", exact: true })
    .click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "desktop-action").length)
    .toBe(2);
  expect(
    host.calls.filter((c) => c.method === "desktop-action").at(-1)!.params
      .action,
  ).toBe("restore");
});

test("Native preview rectangles are bounded and clear on dialogs and navigation", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 900 });
  const host = await open(page, {}, { startPage: "Overview" });
  await expect
    .poll(() =>
      host.calls.some(
        (c) =>
          c.method === "previews" &&
          Array.isArray(c.params.items) &&
          c.params.items.length > 0,
      ),
    )
    .toBe(true);
  for (const call of host.calls.filter((c) => c.method === "previews")) {
    const items = call.params.items as {
      rect: { x: number; y: number; width: number; height: number };
    }[];
    expect(items.length).toBeLessThanOrEqual(32);
    for (const { rect } of items) {
      expect(rect.x).toBeGreaterThanOrEqual(0);
      expect(rect.y).toBeGreaterThanOrEqual(0);
      expect(rect.x + rect.width).toBeLessThanOrEqual(1100);
      expect(rect.y + rect.height).toBeLessThanOrEqual(900);
    }
  }
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  await expect
    .poll(
      () =>
        host.calls.filter((c) => c.method === "previews").at(-1)!.params.items,
    )
    .toEqual([]);
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close", exact: true })
    .click();
  await page.getByRole("button", { name: "General", exact: true }).click();
  await expect
    .poll(
      () =>
        host.calls.filter((c) => c.method === "previews").at(-1)!.params.items,
    )
    .toEqual([]);
});

test("Native import waits for the file picker and previews before storing; cancel is harmless", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  await page.getByRole("button", { name: "Import theme", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Import theme", exact: true }),
  ).toBeEnabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  let finish!: () => void;
  host.fileGate = new Promise<void>((resolve) => {
    finish = resolve;
  });
  host.importDocument = JSON.stringify({
    version: 1,
    kind: "theme",
    name: "Evening",
    values: { theme: "dark" },
  });
  await page.clock.install();
  await page.getByRole("button", { name: "Import theme", exact: true }).click();
  await page.clock.fastForward(21000);
  await expect(
    page.getByRole("button", { name: "Import theme", exact: true }),
  ).toBeDisabled();
  await expect(page.getByRole("alert")).toHaveCount(0);
  finish();
  await expect(
    page.getByRole("textbox", { name: "Moon import data" }),
  ).toHaveValue(host.importDocument);
  expect(host.calls.filter((c) => c.method === "library-import")).toHaveLength(
    0,
  );
  await page.getByRole("button", { name: "Import to library" }).click();
  await expect(
    page.getByRole("button", { name: "Apply Evening" }),
  ).toBeVisible();
  await page
    .locator(".library-card")
    .filter({ hasText: "Evening" })
    .getByRole("button", { name: "Export", exact: true })
    .click();
  await expect
    .poll(() => host.calls.some((c) => c.method === "library-export-file"))
    .toBe(true);
  expect(
    host.calls.find((c) => c.method === "library-export-file")!.params,
  ).toMatchObject({ suggested_name: "Evening.moon-theme.json" });
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Standalone Overview closes after clean activation; dirty Settings stays open", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await expect(page.locator(".savebar")).toBeHidden();
  await expect(
    page.getByRole("searchbox", { name: "Find an app or window" }),
  ).toBeFocused();
  await page
    .getByRole("button", { name: "Activate Project notes", exact: true })
    .click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "close").length)
    .toBe(1);
  await page.getByRole("button", { name: "General", exact: true }).click();
  await page
    .getByRole("spinbutton", { name: "Inner gap", exact: true })
    .fill("27");
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await page
    .getByRole("button", { name: "Activate Research browser", exact: true })
    .click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(2);
  expect(host.calls.filter((c) => c.method === "close")).toHaveLength(1);
  await page
    .getByRole("searchbox", { name: "Find an app or window" })
    .press("Escape");
  await expect(page.getByRole("dialog")).toContainText("Leave without saving?");
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Save changes" }),
  ).toBeEnabled();
});

for (const visual of [
  {
    name: "overview-desktop-dark",
    width: 1100,
    height: 850,
    page: "Overview",
    scheme: "dark",
    contrast: "none",
  },
  {
    name: "overview-narrow-light",
    width: 370,
    height: 750,
    page: "Overview",
    scheme: "light",
    contrast: "none",
  },
  {
    name: "overview-high-contrast",
    width: 740,
    height: 650,
    page: "Overview",
    scheme: "dark",
    contrast: "active",
  },
  {
    name: "appearance-desktop-light",
    width: 1100,
    height: 850,
    page: "Appearance",
    scheme: "light",
    contrast: "none",
  },
  {
    name: "profiles-narrow-dark",
    width: 370,
    height: 750,
    page: "Workspaces",
    scheme: "dark",
    contrast: "none",
  },
] as const) {
  test(`new surfaces reflow and capture: ${visual.name}`, async ({ page }) => {
    await page.setViewportSize({ width: visual.width, height: visual.height });
    await page.emulateMedia({
      colorScheme: visual.scheme,
      forcedColors: visual.contrast,
      reducedMotion: "reduce",
    });
    await open(page);
    await page
      .getByRole("navigation")
      .getByRole("button", { name: visual.page, exact: true })
      .click();
    if (visual.page === "Overview")
      await expect(
        page.getByRole("button", {
          name: "Activate Project notes",
          exact: true,
        }),
      ).toBeVisible();
    if (visual.page === "Appearance")
      await expect(
        page.getByRole("button", { name: "Apply Forest", exact: true }),
      ).toBeVisible();
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBe(true);
    await page.screenshot({
      path: `../../target/settings-six-polish/${visual.name}.png`,
      fullPage: true,
      animations: "disabled",
    });
    if (visual.page === "Overview") {
      await page
        .getByRole("button", { name: "Options for Project notes", exact: true })
        .click();
      await page
        .getByRole("button", { name: "Create app rule", exact: true })
        .click();
      await expect(
        page.getByRole("button", { name: "Add rule to draft" }),
      ).toBeInViewport();
      const rect = await page.getByRole("dialog").boundingBox();
      expect(rect!.x).toBeGreaterThanOrEqual(0);
      expect(rect!.x + rect!.width).toBeLessThanOrEqual(visual.width);
      await page.screenshot({
        path: `../../target/settings-six-polish/${visual.name}-rule.png`,
        animations: "disabled",
      });
    }
  });
}

test("Window action search stashes only the selected window and keeps the main filter", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "27");
  await navigate(page, "Overview");
  const filter = page.getByLabel("Find an app or window");
  await filter.fill("code");
  const options = page.getByRole("button", {
    name: "Options for Second project",
  });
  await options.press("Enter");
  const find = page.getByRole("combobox", { name: "Find an action" });
  await expect(find).toBeFocused();
  await expect(find).toHaveAccessibleDescription("");
  await find.fill("Scratch");
  const result = page.getByRole("option", { name: "Send to scratchpad" });
  await expect(result).toBeVisible();
  await expect(find).toHaveAttribute("aria-expanded", "true");
  await expect(find).toHaveAttribute(
    "aria-activedescendant",
    (await result.getAttribute("id"))!,
  );
  await find.press("ArrowDown");
  await expect(result).toHaveAttribute("aria-selected", "true");
  await expect(find).toHaveAttribute(
    "aria-activedescendant",
    (await result.getAttribute("id"))!,
  );
  await expect(find).toBeFocused();
  await expect(
    page.getByRole("heading", { name: "Second project" }),
  ).toBeVisible();
  await page.screenshot({
    path: "../../target/settings-polish/action-search.png",
    animations: "disabled",
  });
  await find.press("Enter");
  await expect(options).toBeFocused();
  const target = host.desktop.windows[2]!;
  expect(
    host.calls
      .filter((call) => call.method === "window-action")
      .map((call) => call.params),
  ).toEqual([
    {
      generation: host.desktop.generation,
      revision: host.desktop.revision,
      target: {
        id: target.id,
        process_id: target.process_id,
        process_birth: target.process_birth,
      },
      action: { type: "scratchpad-stash" },
    },
  ]);
  await expect(filter).toHaveValue("code");
  await navigate(page, "General");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("27");
  expect(saveCalls(host)).toHaveLength(0);
});

test("Window action search clears on Escape and closes back to the same filtered row", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const filter = page.getByLabel("Find an app or window");
  await filter.fill("notes");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("window");
  await find.press("ArrowUp");
  await expect(
    page.getByRole("option", { name: "Pin window" }),
  ).toHaveAttribute("aria-selected", "true");
  await find.press("ArrowDown");
  await expect(
    page.getByRole("option", { name: "Move window" }),
  ).toHaveAttribute("aria-selected", "true");
  await find.fill("wibble");
  await expect(page.getByRole("status")).toContainText("No actions match");
  await find.press("Enter");
  await find.press("Escape");
  await expect(find).toHaveValue("");
  await expect(find).toBeFocused();
  await expect(find).toHaveAttribute("aria-expanded", "false");
  await expect(
    page.getByRole("button", { name: "Float window" }),
  ).toBeVisible();
  await find.press("Escape");
  await expect(options).toBeFocused();
  await expect(filter).toHaveValue("notes");
  expect(
    host.calls.filter((c) => ["close", "window-action"].includes(c.method)),
  ).toHaveLength(0);
});

test("Window action search opens the original workspace and tile controls before confirming", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("swap");
  await page.getByRole("option", { name: "Swap or split tiles" }).click();
  await expect(page.getByLabel("Placement", { exact: true })).toBeFocused();
  await expect(
    page.getByRole("button", { name: "Apply layout" }),
  ).toBeEnabled();
  expect(drops(host, false)).toHaveLength(0);
  await find.fill("wind mov");
  await page.getByRole("option", { name: "Move window" }).click();
  const choices = page.getByLabel("Move Code to workspace");
  await expect(choices).toBeFocused();
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
  await choices.selectOption("2");
  await page.getByRole("button", { name: "Move window", exact: true }).click();
  await expect(options).toBeFocused();
  expect(
    host.calls
      .filter((c) => c.method === "window-action")
      .map((c) => c.params.action),
  ).toEqual([{ type: "move-to-workspace", workspace: "2", follow: false }]);
});

test("Window action search opens the group picker and scratchpad name field without submitting", async ({
  page,
}) => {
  const host = await open(page);
  for (const item of host.desktop.windows.slice(0, 2))
    Object.assign(item.state, { can_group: true });
  Object.assign(host.desktop.windows[2]!.state, {
    scratchpad: true,
    can_stash: true,
    can_drop: false,
    visible: false,
  });
  await navigate(page, "Overview");
  const find = page.getByRole("combobox", { name: "Find an action" });
  for (const [title, query, label] of [
    ["Project notes", "group with", "Window to group with"],
    ["Second project", "scratchpad name", "Scratchpad name"],
  ] as const) {
    const opener = page.getByRole("button", { name: `Options for ${title}` });
    await opener.click();
    await find.fill(query);
    await find.press("Enter");
    const field = page.getByLabel(label, { exact: true });
    await expect(field).toBeFocused();
    await field.press("Escape");
    await expect(opener).toBeFocused();
  }
  expect(
    host.calls.filter((c) =>
      ["group-tabs", "window-action"].includes(c.method),
    ),
  ).toHaveLength(0);
});

test("A refreshed swap dialog restores focus only to the same window", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const opener = page.getByRole("button", {
    name: "Options for Project notes",
  });
  const reactivate = () =>
    page.evaluate(() =>
      (window as unknown as { moonActivated(): void }).moonActivated(),
    );
  for (const replaced of [false, true]) {
    await opener.click();
    const find = page.getByRole("combobox", { name: "Find an action" });
    await find.fill("swap");
    await find.press("Enter");
    await expect(page.getByLabel("Placement", { exact: true })).toBeFocused();
    const reads = () => host.calls.filter((c) => c.method === "desktop").length;
    const before = reads();
    if (replaced) {
      host.desktop.revision = "519";
      host.desktop.windows[0]!.process_birth = "901";
    }
    await reactivate();
    await expect.poll(reads).toBeGreaterThan(before);
    if (replaced) {
      await expect(page.getByRole("dialog")).toHaveCount(0);
      await expect(page.getByLabel("Find an app or window")).toBeFocused();
    } else {
      await expect(page.locator(".window-options").first()).toBeEnabled();
      await page.keyboard.press("Escape");
      await expect(opener).toBeFocused();
    }
  }
  expect(drops(host, false)).toHaveLength(0);
});

test("Action search placement discards a stale Jump destination on activation", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("swap");
  await find.press("Enter");
  const jump = page.getByRole("button", { name: "Jump to destination" });
  await expect(jump).toBeVisible();
  await jump.press("Enter");
  host.desktop.revision = "500";
  await page.evaluate(() =>
    (window as unknown as { moonActivated(): void }).moonActivated(),
  );
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(drops(host, false)).toHaveLength(0);
});

test("Window action search explains disabled actions while Moon is paused", async ({
  page,
}) => {
  const host = await open(page);
  host.desktop.paused = true;
  host.desktop.windows[0]!.state.can_pin =
    host.desktop.windows[0]!.state.can_stash = false;
  await navigate(page, "Overview");
  await page.setViewportSize({ width: 740, height: 540 });
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("scratch");
  const disabled = page.getByRole("option", { name: "Send to scratchpad" });
  await expect(find).toHaveAccessibleDescription("This action is unavailable.");
  await expect(disabled).toHaveAccessibleDescription(/Moon is paused/);
  await expect(disabled).toHaveAttribute("aria-disabled", "true");
  await find.press("ArrowDown");
  await find.press("Enter");
  await disabled.dispatchEvent("click");
  await expect(find).toBeFocused();
  await page.screenshot({
    path: "../../target/settings-polish/action-paused.png",
    animations: "disabled",
  });
  await find.fill("rule");
  await page.getByRole("option", { name: "Create app rule" }).click();
  await expect(
    page.getByRole("dialog", { name: "Always place this app" }),
  ).toBeVisible();
  expect(
    host.calls.filter((c) => ["window-action", "save"].includes(c.method)),
  ).toHaveLength(0);
});

for (const change of [
  "revision",
  "generation",
  "focus",
  "closure",
  "process",
  "birth",
  "failure",
] as const) {
  test(`Window action search rejects stale ${change} and offers a refresh`, async ({
    page,
  }) => {
    const host = await open(page, {}, { startPage: "Overview" });
    const filter = page.getByLabel("Find an app or window");
    await filter.fill("code");
    const options = page.getByRole("button", {
      name: "Options for Second project",
    });
    await options.click();
    const find = page.getByRole("combobox", { name: "Find an action" });
    await find.fill("pin");
    const item = host.desktop.windows[2]!;
    switch (change) {
      case "revision":
        host.desktop.revision = "12345678901234567891";
        break;
      case "generation":
        host.desktop.generation = "4000:134391583249052814";
        break;
      case "focus":
        host.desktop.windows[0]!.state.focused = false;
        host.desktop.windows[1]!.state.focused = true;
        break;
      case "closure":
        host.desktop.windows.pop();
        break;
      case "process":
        item.process_id = "4100";
        break;
      case "birth":
        item.process_birth = "134391583249052814";
        break;
      case "failure":
        host.methodErrors.desktop = {
          code: "stopped",
          message: "Moon stopped.",
          help: "Try again.",
        };
        break;
    }
    await page.evaluate(() =>
      (window as unknown as { moonActivated(): void }).moonActivated(),
    );
    await find.press("Enter");
    const dialog = page.getByRole("dialog");
    const refresh = dialog.getByRole("button", { name: "Refresh windows" });
    await expect(refresh).toBeFocused();
    await expect(dialog.getByRole("status")).toContainText(
      change === "failure" ? "couldn’t check" : "desktop changed",
    );
    await expect(
      dialog.getByRole("button", { name: "Pin window" }),
    ).toHaveCount(0);
    delete host.methodErrors.desktop;
    await refresh.click();
    await expect(dialog).toHaveCount(0);
    await expect(
      ["closure", "birth", "process"].includes(change) ? filter : options,
    ).toBeFocused();
    await expect(filter).toHaveValue("code");
    expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
      0,
    );
  });
}

test("Window action search ignores duplicate submits and late checks after cancellation", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("scratch");
  let release!: () => void;
  host.desktopGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const before = host.calls.filter((c) => c.method === "desktop").length;
  await find.press("Enter");
  await expect(page.getByRole("status")).toContainText("Checking this window");
  await find.press("Enter");
  await find.press("Escape");
  await expect(find).toHaveValue("");
  expect(host.calls.filter((c) => c.method === "desktop")).toHaveLength(
    before + 1,
  );
  release();
  await find.fill("float");
  await find.press("Enter");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect
    .poll(() =>
      host.calls
        .filter((c) => c.method === "window-action")
        .map((c) => c.params.action),
    )
    .toEqual([{ type: "float" }]);
});

test("Window action search waits for the new catalog before opening Options", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await expect(options).toBeEnabled();
  let release!: () => void;
  host.desktopGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await expect(options).toBeDisabled();
  host.desktop.revision = "12345678901234567891";
  release();
  await options.click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("pin");
  await find.dispatchEvent("keydown", { key: "Enter", isComposing: true });
  await find.dispatchEvent("keydown", { key: "Enter", repeat: true });
  await expect(find).toBeFocused();
  await find.press("Enter");
  await expect(options).toBeFocused();
  expect(
    host.calls
      .filter((c) => c.method === "window-action")
      .map((c) => c.params.revision),
  ).toEqual([host.desktop.revision]);
});

test("Window action search keeps long window titles and results in view on a small display", async ({
  page,
}) => {
  const host = await open(page);
  const first = host.desktop.windows[0]!;
  first.title = "A".repeat(256);
  await page.setViewportSize({ width: 740, height: 540 });
  await navigate(page, "Overview");
  await page
    .getByRole("button", { name: "Options for " + first.title })
    .click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("a");
  await find.press("ArrowUp");
  const dialog = page.getByRole("dialog");
  await expect(
    dialog.getByRole("heading", { name: first.title }),
  ).toBeInViewport();
  await expect(find).toBeInViewport();
  await expect(dialog.locator('[aria-selected="true"]')).toBeInViewport();
  expect(
    await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth),
  ).toBe(true);
});

test("Window action search does nothing if Options closes during a check", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const find = page.getByRole("combobox", { name: "Find an action" });
  let release!: () => void;
  host.desktopGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await find.fill("pin");
  await find.press("Enter");
  await expect(page.getByRole("status")).toContainText("Checking this window");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close", exact: true })
    .click();
  await expect(options).toBeFocused();
  await page
    .getByRole("button", { name: "Options for Second project" })
    .click();
  release();
  await find.fill("rule");
  await find.press("Enter");
  await expect(
    page.getByRole("dialog", { name: "Always place this app" }),
  ).toBeVisible();
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
});

test("Window action search returns to Start Moon if the daemon stays stopped", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  host.stopped = true;
  const find = page.getByRole("combobox", { name: "Find an action" });
  await find.fill("pin");
  await find.press("Enter");
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Refresh windows" })
    .click();
  await expect(page.getByRole("button", { name: "Start Moon" })).toBeFocused();
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
});

test("Pinning, scratchpad and release use guarded window actions while preserving drafts", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "27");
  await navigate(page, "Overview");
  const item = host.desktop.windows[0]!;
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  const dialog = page.getByRole("dialog");
  const run = async (
    label: string,
    action: string,
    next: Partial<typeof item.state>,
  ) => {
    Object.assign(item.state, next);
    const count = host.calls.filter((c) => c.method === "window-action").length;
    await dialog.getByRole("button", { name: label, exact: true }).click();
    await expect(options).toBeFocused();
    const calls = host.calls.filter((c) => c.method === "window-action");
    expect(calls).toHaveLength(count + 1);
    expect(calls.at(-1)?.params).toEqual({
      generation: host.desktop.generation,
      revision: host.desktop.revision,
      target: {
        id: item.id,
        process_id: item.process_id,
        process_birth: item.process_birth,
      },
      action: { type: action },
    });
  };
  await options.click();
  await expect(
    dialog.getByRole("button", { name: "Pin window" }),
  ).toHaveAccessibleDescription(/across workspaces/);
  await page.screenshot({
    path: "../../target/settings-polish/window-tools.png",
    animations: "disabled",
  });
  await run("Pin window", "pin", {
    pinned: true,
    floating: true,
    can_drop: false,
    can_stash: false,
  });
  await expect(page.getByText("Code · Pinned", { exact: true })).toBeVisible();
  await options.click();
  await expect(dialog.getByText("Send to scratchpad")).toHaveCount(0);
  await run("Unpin window", "unpin", { pinned: false, can_stash: true });
  await options.click();
  await run("Send to scratchpad", "scratchpad-stash", {
    scratchpad: true,
    can_pin: false,
    visible: false,
  });
  await expect(
    page.getByRole("button", { name: "Move Project notes" }),
  ).toBeDisabled();
  await expect(
    page.locator(`.window-preview[data-window-id="${item.id}"]`),
  ).toHaveCount(0);
  await options.click();
  await expect(dialog.getByText("Move window", { exact: true })).toHaveCount(0);
  await expect(dialog.getByText("Tile window", { exact: true })).toHaveCount(0);
  await run("Show window", "scratchpad-show", {
    scratchpad_shown: true,
    visible: true,
  });
  await options.click();
  await run("Hide window", "scratchpad-hide", {
    scratchpad_shown: false,
    visible: false,
  });
  await options.click();
  await run("Return to tiling", "scratchpad-release", {
    scratchpad: false,
    visible: true,
    can_pin: true,
    can_drop: true,
    floating: false,
  });
  await navigate(page, "General");
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("27");
  expect(saveCalls(host)).toHaveLength(0);
});

test("Scratchpad names stay on the selected window, reject duplicates and filter Overview", async ({
  page,
}) => {
  const host = await open(page);
  const [shell, web] = host.desktop.windows;
  for (const item of [shell, web])
    Object.assign(item!.state, {
      scratchpad: true,
      visible: false,
      can_pin: false,
      can_drop: false,
      floating: true,
    });
  web!.state.scratchpad_name = "Browser";
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const name = page.getByLabel("Scratchpad name", { exact: true });
  const save = page.getByRole("button", { name: "Save name", exact: true });
  for (const value of ["browser", ";", "x".repeat(33)]) {
    await name.fill(value);
    await expect(name).toHaveAttribute("aria-invalid", "true");
    await expect(save).toBeDisabled();
  }
  expect(
    host.calls.filter((call) => call.method === "window-action"),
  ).toHaveLength(0);
  await name.fill("Build shell");
  await expect(name).toHaveAccessibleDescription(
    /scratchpad toggle Build shell/,
  );
  await expect(save).toBeEnabled();
  await page.screenshot({
    path: "../../target/settings-polish/scratchpad-name.png",
    animations: "disabled",
  });
  shell!.state.scratchpad_name = "Build shell";
  await name.press("Enter");
  await expect(options).toBeFocused();
  const calls = () =>
    host.calls.filter((call) => call.method === "window-action");
  expect(calls().at(-1)?.params).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    target: {
      id: shell!.id,
      process_id: shell!.process_id,
      process_birth: shell!.process_birth,
    },
    action: { type: "scratchpad-name", name: "Build shell" },
  });
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("build shell");
  await expect(page.locator(".desktop-window")).toHaveCount(1);
  await expect(page.locator(".desktop-window")).toContainText("Build shell");
  await options.click();
  await expect(name).toHaveValue("Build shell");
  await name.fill("");
  shell!.state.scratchpad_name = undefined;
  await page.getByRole("button", { name: "Clear name" }).click();
  await expect.poll(() => calls().length).toBe(2);
  expect(calls().at(-1)?.params.action).toEqual({
    type: "scratchpad-name",
    name: "",
  });
  expect(saveCalls(host)).toHaveLength(0);
});

test("A named scratchpad shortcut requires a valid name and saves only the toggle command", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Shortcuts");
  await page.getByRole("button", { name: "Add shortcut" }).click();
  await change(page, "Key chord", "alt+ctrl+t");
  const picker = page.getByLabel("Shortcut action", { exact: true });
  await picker.selectOption({
    label: "Show or hide a named scratchpad window",
  });
  const field = page.getByRole("textbox", { name: "Scratchpad name" });
  await expect(field).toBeFocused();
  const add = page.getByRole("button", { name: "Add", exact: true });
  await add.click();
  await expect(field).toBeFocused();
  await field.fill("Log;book");
  await expect(field).toHaveAttribute("aria-invalid", "true");
  await picker.selectOption("scratchpad toggle");
  await expect(field).toHaveCount(0);
  const commands = page.getByLabel("Commands", { exact: true });
  await expect(commands).toHaveValue("scratchpad toggle");
  await expect(commands).toBeEditable();
  await picker.selectOption("named-scratchpad");
  await field.fill("Build shell");
  await expect(commands).toHaveValue("scratchpad toggle Build shell");
  await expect(commands).not.toBeEditable();
  await page.screenshot({
    path: "../../target/settings-polish/scratchpad-binding.png",
    animations: "disabled",
  });
  await add.click();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    {
      op: "set",
      path: ["bindings", "alt+ctrl+t"],
      value: ["scratchpad toggle Build shell"],
    },
  ]);
});

test("Searching the scratchpad summons a hidden window instead of sending focus to it", async ({
  page,
}) => {
  const host = await open(page);
  Object.assign(host.desktop.windows[1]!.state, {
    scratchpad: true,
    can_pin: false,
    can_drop: false,
    visible: false,
    floating: true,
  });
  await navigate(page, "Overview");
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("scratchpad");
  await expect(
    page.getByRole("button", { name: "Show Research browser from scratchpad" }),
  ).toBeVisible();
  await expect(page.locator(".workspace-canvas")).toHaveCount(0);
  await search.press("Enter");
  await expect
    .poll(
      () => host.calls.find((c) => c.method === "window-action")?.params.action,
    )
    .toEqual({ type: "scratchpad-show" });
});

test("Workspace previews and pin rules stay in the draft until saved", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Appearance");
  const previews = page.getByRole("switch", { name: "Workspace previews" });
  await expect(previews).toBeChecked();
  await previews.uncheck();
  await navigate(page, "Overview");
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await page.getByRole("button", { name: "Create app rule" }).click();
  await page.getByLabel("Rule behavior").selectOption("pin");
  await page.getByRole("button", { name: "Add rule to draft" }).click();
  await expect(page.getByLabel("App behavior")).toHaveValue("pin");
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
  await navigate(page, "Shortcuts");
  await page.getByRole("button", { name: "Add shortcut" }).click();
  await page.getByLabel("Shortcut action").selectOption("scratchpad toggle");
  await expect(page.getByLabel("Commands", { exact: true })).toHaveValue(
    "scratchpad toggle",
  );
  await page.getByLabel("Key chord", { exact: true }).fill("alt+ctrl+x");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["bar", "workspace-previews"], value: false },
    {
      op: "set",
      path: ["rules"],
      value: [
        { commands: ["pin"], matches: [{ process: { equals: "Code" } }] },
      ],
    },
    {
      op: "set",
      path: ["bindings", "alt+ctrl+x"],
      value: ["scratchpad toggle"],
    },
  ]);
});

test("Desktop tile dragging is opt-in and independent of Overview", async ({
  page,
}) => {
  const host = await open(page);
  const check = page.getByRole("switch", {
    name: "Drag tiles by the title bar",
  });
  await expect(check).not.toBeChecked();
  await check.check();
  await navigate(page, "Overview");
  await expect(
    page.getByRole("button", { name: "Arrange Project notes" }),
  ).toBeVisible();
  await navigate(page, "General");
  await expect(check).toBeChecked();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]?.params.edits).toEqual([
    { op: "set", path: ["tile-drag"], value: true },
  ]);
});

const drops = (host: Host, preview: boolean) =>
  host.calls.filter(
    (c) => c.method === "tile-drop" && c.params.preview === preview,
  );
async function beginTileDrag(page: Page, target: string) {
  const from = (await page
    .getByRole("button", { name: "Arrange Project notes" })
    .boundingBox())!;
  const to = (await page
    .getByRole("button", { name: `Arrange ${target}` })
    .boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  return (x: number, y: number) =>
    page.mouse.move(to.x + to.width * x, to.y + to.height * y);
}

test("Overview previews each changed zone once and commits only the final swap", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const move = await beginTileDrag(page, "Research browser");
  for (const [x, y, zone] of [
    [0.5, 0.1, "top"],
    [0.91, 0.4, "right"],
    [0.5, 0.91, "bottom"],
    [0.1, 0.6, "left"],
    [0.5, 0.5, "center"],
  ] as const) {
    await move(x, y);
    await expect.poll(() => drops(host, true).at(-1)?.params.zone).toBe(zone);
    await expect(page.locator(".tile-landing")).toBeVisible();
    await expect(page.locator(".tile-return")).toHaveCount(
      zone === "center" ? 1 : 0,
    );
    if (zone === "left") {
      const bounds = await page.locator(".tile-landing").evaluate((node) => {
        const s = (node as HTMLElement).style;
        return [s.left, s.top, s.width, s.height];
      });
      expect(bounds).toEqual(["10%", "10%", "40%", "75%"]);
    }
  }
  for (const x of [0.45, 0.4, 0.48]) await move(x, 0.5);
  expect(await page.locator(".tile-landing").boundingBox()).toEqual(
    await page
      .getByRole("button", { name: "Arrange Research browser" })
      .boundingBox(),
  );
  expect(await page.locator(".tile-return").boundingBox()).toEqual(
    await page
      .getByRole("button", { name: "Arrange Project notes" })
      .boundingBox(),
  );
  await expect(page.locator(".tile-return")).toContainText("Arc");
  await expect(page.locator(".swap-incoming")).toContainText("Code");
  expect(drops(host, true)).toHaveLength(5);
  expect(drops(host, false)).toHaveLength(0);
  await expect(page.locator(".window-drag-ghost")).toHaveText("Swap with Arc");
  await page.screenshot({
    path: "../../target/settings-polish/tile-placement.png",
    animations: "disabled",
  });
  await page.mouse.up();
  await expect.poll(() => drops(host, false).length).toBe(1);
  expect(drops(host, false)[0]?.params).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    source: {
      id: "9007199254740993",
      process_id: "4000",
      process_birth: "134391583249052813",
    },
    target: {
      id: "9007199254740994",
      process_id: "4000",
      process_birth: "134391583249052813",
    },
    zone: "center",
    preview: false,
  });
  await expect(page.locator(".tile-landing")).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
});

test("Overview coalesces slow cross-workspace previews and cancels cleanly on Escape", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  let release!: () => void;
  host.tilePreviewGate = new Promise((resolve) => {
    release = resolve;
  });
  const move = await beginTileDrag(page, "Second project");
  await move(0.5, 0.5);
  await expect.poll(() => drops(host, true).length).toBe(1);
  await move(0.05, 0.5);
  await expect(page.locator(".window-drag-ghost")).toHaveText("Left of Code");
  await move(0.5, 0.9);
  await expect(page.locator(".window-drag-ghost")).toHaveText("Below Code");
  expect(drops(host, true)).toHaveLength(1);
  release();
  await expect(
    page.locator('.workspace-card[data-workspace="2"] .tile-landing'),
  ).toBeVisible();
  expect(drops(host, true).map((m) => m.params.zone)).toEqual([
    "center",
    "bottom",
  ]);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".tile-landing")).toHaveCount(0);
  expect(drops(host, false)).toHaveLength(0);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
});

test("Keyboard tile placement previews a guarded split, blocks stale commits and restores focus", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const source = page.getByRole("button", {
    name: "Options for Project notes",
  });
  const place = page.getByText("Swap or split tiles", { exact: true });
  const confirm = page.getByRole("button", {
    name: "Apply layout",
    exact: true,
  });
  await source.press("Enter");
  await place.press("Enter");
  await page.getByLabel("Destination tile").selectOption("9007199254740995");
  await page.getByLabel("Placement", { exact: true }).selectOption("top");
  await expect(page.getByRole("status")).toHaveText(
    "Place Project notes above Second project on workspace 2.",
  );
  await expect(confirm).toBeEnabled();
  await page.screenshot({
    path: "../../target/settings-polish/keyboard-placement.png",
    animations: "disabled",
  });
  await confirm.press("Enter");
  await expect(source).toBeFocused();
  expect(drops(host, false).map((m) => m.params.zone)).toEqual(["top"]);
  expect(drops(host, false)[0]?.params.target).toMatchObject({
    id: "9007199254740995",
  });
  host.methodErrors["tile-drop"] = {
    code: "stale",
    message: "Desktop changed.",
    help: "Refresh and try again.",
  };
  await source.press("Enter");
  await place.press("Enter");
  await expect(page.getByRole("dialog").getByRole("status")).toContainText(
    "Desktop changed",
  );
  await expect(confirm).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(source).toBeFocused();
  expect(drops(host, false)).toHaveLength(1);
});

test("Ineligible and legacy tiles offer no swap or split", async ({ page }) => {
  const host = await open(page);
  host.desktop.windows[0]!.state.can_drop = false;
  Object.assign(host.desktop.windows[1]!.state, { can_drop: undefined });
  host.desktop.windows[2]!.state.floating = true;
  await navigate(page, "Overview");
  await expect(
    page.getByRole("button", { name: "Options for Project notes" }),
  ).toBeVisible();
  await expect(page.locator("button.window-preview")).toHaveCount(0);
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await expect(page.getByText("Swap or split tiles")).toHaveCount(0);
  expect(drops(host, true)).toHaveLength(0);
});

test("Pointer move cancels on Escape, restores previews, and ignores suspended windows", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const handle = page.getByRole("button", {
    name: "Move Research browser",
    exact: true,
  });
  const source = (await handle.boundingBox())!;
  const destination = (await page
    .locator('.workspace-card[data-workspace="2"]')
    .boundingBox())!;
  await page.mouse.move(
    source.x + source.width / 2,
    source.y + source.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(destination.x + 50, destination.y + 25, { steps: 4 });
  await expect(page.locator('.workspace-card[data-workspace="2"]')).toHaveClass(
    /drop-target/,
  );
  await expect
    .poll(
      () =>
        host.calls.filter((c) => c.method === "previews").at(-1)?.params.items,
    )
    .toEqual([]);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(page.locator(".window-drag-ghost")).toHaveCount(0);
  await expect(page.locator(".drop-target")).toHaveCount(0);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
  await expect
    .poll(
      () =>
        (
          host.calls.filter((c) => c.method === "previews").at(-1)?.params
            .items as unknown[]
        )?.length,
    )
    .toBeGreaterThan(0);
  host.desktop.windows[1]!.state.suspended = true;
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await expect(handle).toBeDisabled();
});

test("Touch pointer capture moves a window without HTML drag APIs", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  const from = (await page
    .getByRole("button", { name: "Move Project notes", exact: true })
    .boundingBox())!;
  const to = (await page
    .locator('.workspace-card[data-workspace="2"]')
    .boundingBox())!;
  const client = await page.context().newCDPSession(page);
  await client.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [{ x: from.x + from.width / 2, y: from.y + from.height / 2 }],
  });
  await client.send("Input.dispatchTouchEvent", {
    type: "touchMove",
    touchPoints: [{ x: to.x + 40, y: to.y + 25 }],
  });
  await expect(page.locator('.workspace-card[data-workspace="2"]')).toHaveClass(
    /drop-target/,
  );
  await client.send("Input.dispatchTouchEvent", {
    type: "touchEnd",
    touchPoints: [],
  });
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(1);
  expect(
    host.calls.find((c) => c.method === "window-action")!.params.action,
  ).toEqual({ type: "move-to-workspace", workspace: "2", follow: false });
  await client.detach();
});

test("Ten workspaces prioritize active and occupied cards while empty targets stay compact and usable", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 1000 });
  const host = await open(page, {}, { startPage: "Overview" });
  const original = structuredClone(host.desktop.windows[0]!);
  host.desktop.windows[0]!.workspace = "10";
  host.desktop.windows[1]!.state.visible = false;
  host.desktop.windows.push({
    ...original,
    id: "9007199254740996",
    process: "Claude",
    title: "Current conversation",
    workspace: "10",
    state: { ...original.state, focused: false },
  });
  host.desktop.total_windows = 4;
  host.desktop.active_workspace = "10";
  const bounds = host.desktop.workspaces[0]!.bounds;
  host.desktop.workspaces = Array.from({ length: 10 }, (_, index) => ({
    name: String(index + 1),
    monitor_id: "3229624234",
    active: index === 9,
    windows: index === 9 ? 2 : index < 2 ? 1 : 0,
    bounds,
  }));
  await page.getByRole("button", { name: "Refresh windows" }).click();
  const cards = page.locator(".workspace-card");
  const configured = Array.from({ length: 10 }, (_, i) => String(i + 1));
  const ordered = ["10", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
  await expect
    .poll(() =>
      cards.evaluateAll((nodes) =>
        nodes.map((node) => (node as HTMLElement).dataset.workspace),
      ),
    )
    .toEqual(ordered);
  await expect(
    page.getByRole("button", { name: "Activate Current conversation" }),
  ).toBeInViewport();
  await expect(page.locator(".workspace-empty .workspace-canvas")).toHaveCount(
    0,
  );
  await expect(page.locator(".workspace-empty")).toHaveCount(7);
  for (const card of await page.locator(".workspace-empty").all())
    expect((await card.boundingBox())!.height).toBeLessThan(120);
  await expect(
    page.locator('.workspace-card[data-workspace="10"] .workspace-canvas'),
  ).toHaveCount(1);

  // The reordered display must not reorder the explicit keyboard Move choices.
  const handle = page.getByRole("button", {
    name: "Move Research browser",
    exact: true,
  });
  await handle.focus();
  await handle.press("Enter");
  await expect
    .poll(() =>
      page
        .getByRole("combobox", { name: "Move Arc to workspace" })
        .locator("option")
        .evaluateAll((nodes) =>
          nodes.map((node) => (node as HTMLOptionElement).value),
        ),
    )
    .toEqual(configured);
  await page
    .getByRole("dialog")
    .getByRole("button", { name: "Close", exact: true })
    .click();

  const source = (await handle.boundingBox())!;
  const target = (await page
    .locator('.workspace-card[data-workspace="3"]')
    .boundingBox())!;
  await page.mouse.move(
    source.x + source.width / 2,
    source.y + source.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(
    target.x + target.width / 2,
    target.y + target.height / 2,
    { steps: 6 },
  );
  await expect(page.locator('.workspace-card[data-workspace="3"]')).toHaveClass(
    /drop-target/,
  );
  await page.mouse.up();
  await expect
    .poll(
      () => host.calls.filter((call) => call.method === "window-action").length,
    )
    .toBe(1);
  expect(
    host.calls.find((call) => call.method === "window-action")!.params,
  ).toMatchObject({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    target: { id: "9007199254740994" },
    action: { type: "move-to-workspace", workspace: "3", follow: false },
  });

  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("Second project");
  await expect(cards).toHaveCount(1);
  await expect(cards.first()).toHaveAttribute("data-workspace", "2");
  await search.press("ArrowDown");
  await expect(
    page.getByRole("button", { name: "Activate Second project", exact: true }),
  ).toBeFocused();
  await page.getByRole("button", { name: "Clear search", exact: true }).click();
  await expect
    .poll(() =>
      cards.evaluateAll((nodes) =>
        nodes.map((node) => (node as HTMLElement).dataset.workspace),
      ),
    )
    .toEqual(ordered);
  expect(host.calls.filter((call) => call.method === "save")).toHaveLength(0);
});

test("Recovery claims its guard before an asynchronous desktop query", async ({
  page,
}) => {
  const host = await open(page);
  await page.getByRole("button", { name: "About", exact: true }).click();
  let release!: () => void;
  host.desktopGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.getByRole("button", { name: "Pause Moon", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Pause Moon", exact: true }),
  ).toBeDisabled();
  await page
    .getByRole("button", { name: "Pause Moon", exact: true })
    .dispatchEvent("click");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "desktop").length)
    .toBe(1);
  expect(host.calls.filter((c) => c.method === "desktop-action")).toHaveLength(
    0,
  );
  release();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "desktop-action").length)
    .toBe(1);
});

test("Live Overview survives invalid saved settings without enabling draft editing", async ({
  page,
}) => {
  const host = await open(
    page,
    {},
    {
      startPage: "Overview",
      loadError: {
        code: "invalid",
        message: "Saved TOML has an invalid value.",
        help: "Fix the saved file.",
      },
    },
  );
  await expect(
    page.getByText("Saved settings could not be opened.", { exact: false }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  await expect(
    page.getByRole("button", { name: "Create app rule", exact: true }),
  ).toBeDisabled();
  await expect(
    page.getByRole("button", { name: "Float window", exact: true }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "Float window", exact: true }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(1);
  await page
    .getByRole("searchbox", { name: "Find an app or window" })
    .fill("research");
  await page
    .getByRole("searchbox", { name: "Find an app or window" })
    .press("Enter");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "close").length)
    .toBe(1);
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Library names validate Unicode length and palette swatches use actual tokens", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Appearance");
  await expect(page.getByRole("button", { name: "Apply Linen" })).toBeVisible();
  await expect(
    page.locator(".library-card").first().locator(".swatches i").last(),
  ).toHaveCSS("background-color", "rgb(77, 112, 86)");
  await page.getByRole("button", { name: "Save your theme" }).click();
  const name = page.getByRole("textbox", { name: "Saved item name" });
  await name.fill("x".repeat(65));
  await expect(
    page.getByRole("button", { name: "Save to library" }),
  ).toBeDisabled();
  await name.fill("Desk/Work");
  await expect(
    page.getByRole("button", { name: "Save to library" }),
  ).toBeDisabled();
  await name.fill("🌙".repeat(64));
  await expect(
    page.getByRole("button", { name: "Save to library" }),
  ).toBeEnabled();
  await page.getByRole("button", { name: "Save to library" }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "library-save").length)
    .toBe(1);
  expect(host.calls.find((c) => c.method === "library-save")!.params.name).toBe(
    "🌙".repeat(64),
  );
});

test("Rule match preview uses the daemon's ASCII-only case folding", async ({
  page,
}) => {
  const host = await open(page);
  host.desktop.windows[0]!.process = "Äpp";
  host.desktop.windows[1]!.process = "äpp";
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await page
    .getByRole("button", { name: "Options for Project notes", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Create app rule", exact: true })
    .click();
  await expect(page.getByRole("dialog")).toContainText(
    "1 managed window currently matches",
  );
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(host.calls.filter((c) => c.method === "save")).toHaveLength(0);
});

test("Overview starts a stopped daemon, reconnects and retains the draft", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview", stopped: true });
  const start = page.getByRole("button", { name: "Start Moon", exact: true });
  await expect(start).toBeVisible();
  await expect(page.locator(".notice.error:visible")).toHaveCount(0);
  await navigate(page, "General");
  await change(page, "Inner gap", "27");
  await navigate(page, "Overview");
  host.methodErrors["start-moon"] = {
    code: "launch",
    message: "Moon could not start.",
    help: "Close the other window manager.",
  };
  await start.click();
  await expect(
    page.getByText("Moon could not start. Close the other window manager."),
  ).toBeVisible();
  delete host.methodErrors["start-moon"];
  await start.click();
  await expect(
    page.getByRole("button", { name: "Activate Project notes" }),
  ).toBeVisible();
  await expect(page.locator(".sidebar-foot")).toContainText("Moon is running");
  host.stopped = true;
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await expect(start).toBeVisible();
  await expect(page.locator(".sidebar-foot")).toContainText(
    "Moon is not running",
  );
  await expect(page.locator(".workspace-card")).toHaveCount(0);
  host.stopped = false;
  await page.getByRole("button", { name: "Check status" }).click();
  await expect(
    page.getByRole("button", { name: "Activate Project notes" }),
  ).toBeVisible();
  await navigate(page, "General");
  await expect(
    page.getByRole("spinbutton", { name: "Inner gap", exact: true }),
  ).toHaveValue("27");
  expect(host.calls.some((call) => call.method === "save")).toBe(false);
});

test("Overview shows a real desktop failure without offering to launch a duplicate", async ({
  page,
}) => {
  const host = await open(page);
  host.methodErrors.desktop = {
    code: "permission",
    message: "Access denied.",
    help: "",
  };
  await navigate(page, "Overview");
  await expect(page.locator(".desktop-panel .notice.error")).toContainText(
    "Access denied.",
  );
  await expect(
    page.getByRole("button", { name: "Start Moon", exact: true }),
  ).toHaveCount(0);
});

test("A clean standalone Overview reserves the full client height for its canvas", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1100, height: 850 });
  await open(page, {}, { startPage: "Overview" });
  await expect(page.locator(".savebar")).toBeHidden();
  expect(
    await page
      .locator(".scroll")
      .evaluate((node) => node.getBoundingClientRect().bottom),
  ).toBe(850);
  await page.screenshot({
    path: "../../target/settings-six-polish/overview-standalone-dark.png",
    animations: "disabled",
  });
  await page.getByRole("button", { name: "General", exact: true }).click();
  await expect(page.locator(".savebar")).toBeVisible();
  await page
    .getByRole("spinbutton", { name: "Inner gap", exact: true })
    .fill("27");
  await page.getByRole("button", { name: "Overview", exact: true }).click();
  await expect(page.locator(".savebar")).toBeVisible();
});

test("startup preference changes immediately without saving or discarding the desktop draft", async ({
  page,
}) => {
  const host = await open(page);
  await change(page, "Inner gap", "28");
  let release!: () => void;
  host.startupGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const startup = page.getByRole("switch", {
    name: "Launch Moon when I sign in",
  });
  await expect(startup).toBeChecked();
  await startup.uncheck();
  await expect(startup).toBeDisabled();
  expect(
    host.calls.filter((call) => call.method === "startup-set"),
  ).toHaveLength(1);
  expect(saveCalls(host)).toHaveLength(0);
  release();
  await expect(startup).toBeEnabled();
  await expect(startup).not.toBeChecked();
  await expect(page.getByLabel("Inner gap", { exact: true })).toHaveValue("28");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["gaps", "inner"], value: 28 },
  ]);
  expect(host.calls.some((call) => call.method.startsWith("location-"))).toBe(
    false,
  );
});

test("startup errors and unavailable installation keep the confirmed switch state", async ({
  page,
}) => {
  const host = await open(page);
  host.methodErrors["startup-set"] = {
    code: "unavailable",
    message: "Owned startup task could not be changed.",
    help: "Repair Moon Setup.",
  };
  const startup = page.getByRole("switch", {
    name: "Launch Moon when I sign in",
  });
  await startup.click();
  await expect(page.getByRole("alert")).toContainText("Owned startup task");
  await expect(startup).toBeChecked();
  host.startup = {
    available: false,
    enabled: true,
    message: "Install Moon to manage launch on sign-in.",
  };
  await page.getByRole("button", { name: "Retry startup status" }).click();
  await expect(startup).toBeDisabled();
  await expect(page.getByText(host.startup.message)).toBeVisible();
  expect(saveCalls(host)).toHaveLength(0);
});

test("weather uses explicit Windows permission then city disambiguation without zero coordinates or automatic writes", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Bar");
  expect(
    host.calls.filter((call) => call.method.startsWith("location-")),
  ).toHaveLength(0);
  await expect(page.getByText("Weather is off", { exact: true })).toBeVisible();
  host.methodErrors["location-current"] = {
    code: "denied",
    message: "Windows location access is off.",
    help: "Choose a city or open Windows location settings.",
  };
  await page
    .getByRole("button", { name: "Use current location", exact: true })
    .click();
  await expect(page.getByRole("alert")).toContainText(
    "Windows location access is off",
  );
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  await page.getByRole("button", { name: "Windows location settings" }).click();
  expect(
    host.calls.some((call) => call.method === "location-open-settings"),
  ).toBe(true);
  await page.getByRole("searchbox", { name: "City or town" }).fill("Sydney");
  await page.getByRole("button", { name: "Find city", exact: true }).click();
  await expect(
    page.getByRole("button", {
      name: "Sydney, Nova Scotia, Canada",
      exact: true,
    }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Sydney, Nova Scotia, Canada", exact: true })
    .scrollIntoViewIfNeeded();
  await page.screenshot({
    path: "../../target/settings-new-controls/weather-search.png",
  });
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
  await page
    .getByRole("button", {
      name: "Sydney, New South Wales, Australia",
      exact: true,
    })
    .click();
  expect(saveCalls(host)).toHaveLength(0);
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    {
      op: "set",
      path: ["weather"],
      value: {
        latitude: -33.87,
        longitude: 151.21,
        location: "Sydney, New South Wales, Australia",
        "interval-seconds": 900,
      },
    },
  ]);
});

test("current location updates the existing draft in one undo step and keeps its refresh preference", async ({
  page,
}) => {
  const weather = { latitude: 50, longitude: 10, "interval-seconds": 1800 };
  const host = await open(page, { weather });
  await navigate(page, "Bar");
  await expect(
    page.getByRole("heading", { name: "Custom location", exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Use current location", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Current location", exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Undo last change", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Custom location", exact: true }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Use current location", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Current location", exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    {
      op: "set",
      path: ["weather"],
      value: {
        ...weather,
        latitude: host.location.latitude,
        longitude: host.location.longitude,
        location: host.location.label,
      },
    },
  ]);
});

test("a delayed location result cannot overwrite a newer weather choice", async ({
  page,
}) => {
  const host = await open(page, {
    weather: { latitude: 50, longitude: 10, "interval-seconds": 900 },
  });
  await navigate(page, "Bar");
  let release!: () => void;
  host.locationGate = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page
    .getByRole("button", { name: "Use current location", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Turn weather off", exact: true })
    .click();
  release();
  await expect(page.getByRole("alert")).toContainText("weather draft changed");
  await expect(page.getByText("Weather is off", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "reset", path: ["weather"] },
  ]);
});

test("workspace icon picker loads the bundled font and preserves unrelated workspace settings", async ({
  page,
}) => {
  const workspace = {
    name: "Work",
    icon: "\uf0b1",
    monitor: "Desk",
    color: "terracotta",
    gaps: { inner: 12, outer: 20 },
  };
  const host = await open(page, {
    workspaces: [workspace, { name: "Personal" }],
  });
  await navigate(page, "Workspaces");
  const input = page.getByLabel("Icon for workspace Work", { exact: true });
  await expect(input).toHaveValue("\uf0b1");
  await page
    .getByRole("button", { name: "Choose icon", exact: true })
    .first()
    .click();
  const glyph = page.getByRole("button", { name: "Code", exact: true });
  await expect(glyph).toBeVisible();
  expect(
    await page.evaluate(async () => {
      await document.fonts.load('24px "Moon Symbols"', "\uf121");
      return [...document.fonts].some(
        (font) => font.family === "Moon Symbols" && font.status === "loaded",
      );
    }),
  ).toBe(true);
  await page.screenshot({
    path: "../../target/settings-new-controls/icon-picker.png",
  });
  await glyph.click();
  await expect(input).toHaveValue("\uf121");
  await expect(
    page.getByLabel("Icon for workspace Work preview", { exact: true }),
  ).toHaveText("\uf121");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    { op: "set", path: ["workspaces", 0, "icon"], value: "\uf121" },
  ]);
});

test("the appearance preview uses the shipped bar font and default workspace icons", async ({
  page,
}) => {
  await open(page);
  const font = page.waitForResponse((response) =>
    response.url().endsWith("/moon-bar.ttf"),
  );
  await navigate(page, "Appearance");
  expect((await font).ok()).toBe(true);
  const bar = page.locator(".mini-bar");
  for (const workspace of defaults.workspaces.slice(0, 4)) {
    await expect(bar.locator(`[title="${workspace.name}"]`)).toHaveText(
      workspace.icon,
    );
  }
  expect(
    await bar.evaluate(async (element) => {
      await document.fonts.ready;
      return [
        getComputedStyle(element).fontFamily,
        document.fonts.check('14px "JetBrainsMono Nerd Font"'),
      ];
    }),
  ).toEqual([expect.stringContaining("JetBrainsMono"), true]);
});

test("common app rules use behavior and workspace choices while custom rules remain untouched", async ({
  page,
}) => {
  const custom = {
    commands: ["set-floating", "move-to-workspace 1"],
    matches: [{ title: { regex: "special.*" }, class: { equals: "Custom" } }],
  };
  const host = await open(page, {
    workspaces: [{ name: "1" }, { name: "Writing room" }],
    rules: [personalRule, custom],
  });
  await navigate(page, "Rules");
  await page.getByLabel("App name", { exact: true }).fill("Code");
  await page
    .getByLabel("App behavior", { exact: true })
    .first()
    .selectOption("workspace");
  await page
    .getByLabel("Destination workspace", { exact: true })
    .first()
    .selectOption("Writing room");
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    {
      op: "set",
      path: ["rules"],
      value: [
        {
          commands: ['move-to-workspace "Writing room"'],
          matches: [{ process: { equals: "Code" } }],
        },
        custom,
      ],
    },
  ]);
});

test("bar cards preserve custom commands and styling across order and alignment edits", async ({
  page,
}) => {
  const custom = {
    id: "custom",
    format: "{custom}",
    align: "left",
    exec: "echo safe",
    click: "my-alias",
    background: "surface0",
    icon: "\uf121",
    "icon-color": "terracotta",
    "interval-seconds": 30,
    "max-width": 444,
  };
  const clock = {
    id: "clock",
    format: "{clock}",
    align: "right",
    "interval-seconds": 5,
    "max-width": 300,
  };
  const host = await open(page, {
    bar: { ...defaults.bar, widgets: [custom, clock] },
  });
  await navigate(page, "Bar");
  await page.locator(".widget-summary").first().click();
  await page
    .getByLabel("Position of Custom text", { exact: true })
    .selectOption("center");
  await page
    .getByRole("button", { name: "Move later: Custom text", exact: true })
    .click();
  await expect(page.locator(".widget-summary strong")).toHaveText([
    "Clock",
    "Custom text",
  ]);
  await expect(page.locator(".widget-summary").nth(1)).toBeFocused();
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => saveCalls(host).length).toBe(1);
  expect(saveCalls(host)[0]!.params.edits).toEqual([
    {
      op: "set",
      path: ["bar", "widgets"],
      value: [clock, { ...custom, align: "center" }],
    },
  ]);
});

for (const width of [320, 740])
  test(`new controls fit ${width}px with expanded cards and visible save actions`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 740 });
    await open(page, { rules: [personalRule] });
    for (const theme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme: theme });
      for (const name of ["General", "Bar", "Workspaces", "Rules"]) {
        await navigate(page, name);
        if (name === "Bar")
          await page.locator(".widget-summary").first().click();
        expect(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= innerWidth,
          ),
        ).toBe(true);
        await page.screenshot({
          path: `../../target/settings-new-controls/${name.toLowerCase()}-${theme}-${width}.png`,
        });
      }
    }
  });

test("weather source credits open only fixed native attribution destinations without editing the draft", async ({
  page,
}) => {
  const host = await open(page);
  await navigate(page, "Bar");
  await expect(page.getByText("Weather data:", { exact: false })).toContainText(
    "CC BY 4.0",
  );
  expect(
    host.calls.filter((call) => call.method === "location-attribution"),
  ).toHaveLength(0);
  await page.getByRole("button", { name: "Open-Meteo", exact: true }).click();
  await page.getByRole("button", { name: "GeoNames", exact: true }).click();
  expect(
    host.calls
      .filter((call) => call.method === "location-attribution")
      .map((call) => call.params),
  ).toEqual([{ provider: "open-meteo" }, { provider: "geonames" }]);
  expect(saveCalls(host)).toHaveLength(0);
  await expect(
    page.getByRole("button", { name: "Save changes", exact: true }),
  ).toBeDisabled();
});

test("bundled icon bytes preload on General before opening the first picker", async ({
  page,
}) => {
  const font = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/moon-symbols.ttf",
  );
  await open(page);
  await expect(
    page.getByRole("heading", { name: "General", exact: true }),
  ).toBeVisible();
  const response = await font;
  expect(response.status()).toBe(200);
  expect(response.request().resourceType()).toBe("font");
  expect(await response.body()).toEqual(
    await readFile(new URL("../dist/moon-symbols.ttf", import.meta.url)),
  );
});

test("Jump labels select identical titles in visual order and preserve guarded identities", async ({
  page,
}) => {
  const host = await open(page);
  for (const w of host.desktop.windows) {
    w.process = "Arc";
    w.title = "Browser";
  }
  await navigate(page, "Overview");
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("browser");
  await search.press("Tab");
  const jump = page.getByRole("button", { name: "Jump", exact: true });
  await expect(jump).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator(".window-preview .jump-key")).toHaveText([
    "A",
    "B",
    "C",
  ]);
  await expect(page.locator(".window-activate .jump-key")).toHaveText([
    "A",
    "B",
    "C",
  ]);
  await expect(
    page.getByRole("button", { name: "Activate Browser · B" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Arrange Browser · B" }),
  ).toBeVisible();
  const badge = page.locator(".window-preview .jump-key").nth(1);
  const size = await badge.boundingBox();
  expect(size!.width).toBeGreaterThanOrEqual(26);
  expect(size!.height).toBeGreaterThanOrEqual(24);
  await page.screenshot({ path: "../../target/settings-polish/jump.png" });
  await page.keyboard.press("b");
  await expect
    .poll(() =>
      host.calls
        .filter((c) => c.method === "window-action")
        .map((c) => c.params),
    )
    .toEqual([
      {
        generation: host.desktop.generation,
        revision: host.desktop.revision,
        target: {
          id: host.desktop.windows[1]!.id,
          process_id: "4000",
          process_birth: "134391583249052813",
        },
        action: { type: "focus" },
      },
    ]);
});

test("Two-letter Jump stays stable, cancels without losing focus and ignores a changed desktop", async ({
  page,
}) => {
  const host = await open(page);
  const base = host.desktop.windows[0]!;
  host.desktop.windows = Array.from({ length: 27 }, (_, i) => ({
    ...base,
    id: String(900 + i),
    title: `Editor ${i}`,
  }));
  await navigate(page, "Overview");
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("editor");
  const jump = page.getByRole("button", { name: "Jump", exact: true });
  await jump.press("Enter");
  const keys = page.locator(".window-activate .jump-key");
  await expect(keys).toHaveCount(27);
  const original = await keys.allTextContents();
  expect(new Set(original).size).toBe(27);
  expect(original.every((label) => label.length === 2)).toBe(true);
  await page.keyboard.press("b");
  await expect(keys).toHaveText(original);
  await page.keyboard.press("Escape");
  await expect(keys).toHaveCount(0);
  await expect(jump).toBeFocused();
  await expect(search).toHaveValue("editor");
  await search.press("End");
  await page.keyboard.press("x");
  await expect(search).toHaveValue("editorx");
  await search.fill("editor");
  await jump.press("Enter");
  await page.keyboard.press("b");
  await page.keyboard.press("a");
  const calls = () => host.calls.filter((c) => c.method === "window-action");
  await expect.poll(() => calls().length).toBe(1);
  expect(calls()[0]!.params.target).toMatchObject({ id: "926" });
  await jump.press("Enter");
  await page.keyboard.press("b");
  host.desktop.windows.pop();
  host.desktop.revision = "400";
  await page.evaluate(() =>
    (window as unknown as { moonActivated: () => void }).moonActivated(),
  );
  await expect(keys).toHaveCount(0);
  await expect(jump).toBeFocused();
  await page.keyboard.press("a");
  expect(calls()).toHaveLength(1);
  await jump.press("Enter");
  await expect(keys).toHaveCount(26);
  await expect(keys.first()).toHaveText("A");
});
test("Jump chooses a destination only for preview and Escape keeps the dialog open", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await page.getByText("Swap or split tiles", { exact: true }).click();
  const jump = page.getByRole("button", { name: "Jump to destination" });
  await jump.press("Enter");
  await expect(page.locator(".jump-destinations li .jump-key")).toHaveText([
    "A",
    "B",
  ]);
  await page.keyboard.press("Escape");
  await expect(jump).toBeFocused();
  await jump.press("Enter");
  await page.keyboard.press("b");
  await expect(page.getByLabel("Destination tile")).toHaveValue(
    host.desktop.windows[2]!.id,
  );
  await expect(page.getByRole("status")).toContainText("Second project");
  expect(drops(host, false)).toHaveLength(0);
  await page.getByRole("button", { name: "Apply layout" }).click();
  await expect.poll(() => drops(host, false).length).toBe(1);
  expect(drops(host, false)[0]?.params.target).toMatchObject({
    id: host.desktop.windows[2]!.id,
  });
});

test("Jump distinguishes matching destinations by position and discards a stale placement", async ({
  page,
}) => {
  const host = await open(page);
  for (const item of host.desktop.windows.slice(0, 2)) item.title = "Browser";
  await navigate(page, "Overview");
  await page
    .getByRole("button", { name: "Options for Second project" })
    .click();
  await page.getByText("Swap or split tiles", { exact: true }).click();
  const jump = page.getByRole("button", { name: "Jump to destination" });
  await jump.press("Enter");
  const tiles = page.locator(".jump-destinations .window-preview");
  await expect(tiles).toHaveText(["A", "B"]);
  expect((await tiles.nth(0).boundingBox())!.x).toBeLessThan(
    (await tiles.nth(1).boundingBox())!.x,
  );
  await page.keyboard.press("b");
  await expect(page.getByLabel("Destination tile")).toHaveValue(
    host.desktop.windows[1]!.id,
  );
  await jump.press("Enter");
  host.desktop.windows.splice(1, 1);
  host.desktop.revision = "500";
  await page.evaluate(() =>
    (window as unknown as { moonActivated: () => void }).moonActivated(),
  );
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Options for Second project" }),
  ).toBeFocused();
  expect(drops(host, false)).toHaveLength(0);
});

for (const opener of ["Options for Project notes", "Arrange Project notes"]) {
  test(`Jump returns to ${opener} after refresh and rejects a reused handle`, async ({
    page,
  }) => {
    const host = await open(page, {}, { startPage: "Overview" });
    const start = page.getByRole("button", { name: opener, exact: true });
    const reads = () => host.calls.filter((c) => c.method === "desktop").length;
    for (const replaced of [false, true]) {
      await start.press("Enter");
      const dialog = page.getByRole("dialog");
      await dialog.getByText("Swap or split tiles", { exact: true }).click();
      const jump = dialog.getByRole("button", { name: "Jump to destination" });
      await jump.press("Enter");
      const before = reads();
      if (replaced) {
        if (opener.startsWith("Options")) host.desktop.revision = "519";
        host.desktop.windows[0]!.process_birth = "134391583249052815";
      }
      await page.evaluate(() =>
        (window as unknown as { moonActivated(): void }).moonActivated(),
      );
      await expect.poll(reads).toBeGreaterThan(before);
      if (replaced) {
        await expect(dialog).toHaveCount(0);
        await expect(page.getByLabel("Find an app or window")).toBeFocused();
      } else {
        await expect(page.locator(".window-options").first()).toBeEnabled();
        await page.keyboard.press("Escape");
        await expect(jump).toBeFocused();
        await page.keyboard.press("Escape");
        await expect(start).toBeFocused();
      }
    }
    expect(drops(host, false)).toHaveLength(0);
  });
}

test("Borrow here labels the home tile and returns with the same guarded identity", async ({
  page,
}) => {
  const host = await open(page);
  const guest = host.desktop.windows[2]!;
  Object.assign(guest.state, { can_borrow: true });
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Second project",
  });
  const dialog = page.getByRole("dialog");
  await options.click();
  const borrow = dialog.getByRole("button", { name: "Borrow here" });
  await expect(borrow).toHaveAccessibleDescription(/workspace 1 .*place on 2/);
  const home = { ...guest.rect };
  Object.assign(guest.state, {
    can_borrow: false,
    borrowed_on: "1",
    home_rect: home,
    visible: true,
    focused: true,
    can_drop: false,
    can_pin: false,
    can_stash: false,
  });
  guest.rect = { ...home, x: 640, width: 640 };
  host.desktop.windows[0]!.state.focused = false;
  host.desktop.windows[0]!.rect.width = 640;
  host.desktop.windows[1]!.rect = { ...home, x: 1280, width: 640 };
  host.desktop.undo.available = false;
  host.desktop.undo.reason =
    "Return the borrowed window before changing layout history";
  await borrow.press("Enter");
  await expect(
    page.getByRole("button", { name: "Undo layout" }),
  ).toBeDisabled();
  await expect(options).toBeFocused();
  const card = page.locator('.workspace-card[data-workspace="1"]');
  const back = card.getByRole("button", { name: "Return to 2" });
  await expect(back).toHaveAccessibleDescription(/Second project/);
  const frame = (await card.boundingBox())!;
  const control = (await back.boundingBox())!;
  expect(
    frame.x + frame.width - (control.x + control.width),
  ).toBeGreaterThanOrEqual(12);
  await expect(card.locator(".window-preview")).toHaveCount(3);
  await expect(page.locator(".borrowed-home")).toContainText("Borrowed");
  await expect(
    page.getByText("Code · Borrowed on 1", { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Move Second project", exact: true }),
  ).toBeDisabled();
  await page.screenshot({
    path: "../../target/settings-polish/borrow-here.png",
    animations: "disabled",
  });
  await options.click();
  await expect(
    dialog.getByRole("button", { name: "Float window" }),
  ).toHaveCount(0);
  await expect(
    dialog.getByRole("button", { name: "Return to 2" }),
  ).toBeEnabled();
  await page.keyboard.press("Escape");
  Object.assign(guest.state, {
    borrowed_on: null,
    home_rect: null,
    visible: false,
    focused: false,
    can_borrow: true,
  });
  guest.rect = home;
  host.desktop.undo.available = true;
  host.desktop.undo.reason = null;
  await back.press("Enter");
  await expect(options).toBeFocused();
  await expect(back).toHaveCount(0);
  expect(
    host.calls.filter((c) => c.method === "window-action").map((c) => c.params),
  ).toEqual(
    ["borrow-here", "return-borrowed"].map((type) => ({
      generation: host.desktop.generation,
      revision: host.desktop.revision,
      target: {
        id: guest.id,
        process_id: guest.process_id,
        process_birth: guest.process_birth,
      },
      action: { type },
    })),
  );
});

test("Action search supports borrowing and excludes borrowed-window moves", async ({
  page,
}) => {
  const host = await open(page);
  const guest = host.desktop.windows[2]!;
  Object.assign(guest.state, { can_borrow: true });
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Second project",
  });
  await options.click();
  const search = page.getByRole("combobox", { name: "Find an action" });
  await search.fill("borrow");
  await expect(page.getByRole("option", { name: "Borrow here" })).toBeVisible();
  await search.press("Enter");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(1);
  expect(
    host.calls.find((c) => c.method === "window-action")?.params.action,
  ).toEqual({
    type: "borrow-here",
  });
  await expect(options).toBeFocused();
  Object.assign(guest.state, { can_borrow: false, borrowed_on: "1" });
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await options.click();
  await search.fill("move window");
  await expect(page.getByRole("option", { name: "Move window" })).toHaveCount(
    0,
  );
  await search.fill("float window");
  await expect(page.getByRole("option", { name: "Float window" })).toHaveCount(
    0,
  );
  await search.fill("return to 2");
  await expect(page.getByRole("option", { name: "Return to 2" })).toBeVisible();
  await search.press("Enter");
  await expect
    .poll(() => host.calls.filter((c) => c.method === "window-action").length)
    .toBe(2);
  expect(
    host.calls.filter((c) => c.method === "window-action")[1]?.params.action,
  ).toEqual({
    type: "return-borrowed",
  });
});

test("Borrow here is absent on visible tiles and a stale loan is never retried", async ({
  page,
}) => {
  const host = await open(page);
  Object.assign(host.desktop.windows[2]!.state, { can_borrow: true });
  await navigate(page, "Overview");
  await page
    .getByRole("button", { name: "Options for Research browser" })
    .click();
  await expect(page.getByRole("button", { name: "Borrow here" })).toHaveCount(
    0,
  );
  await page.keyboard.press("Escape");
  await page
    .getByRole("button", { name: "Options for Second project" })
    .click();
  host.methodErrors["window-action"] = {
    code: "stale",
    message: "This window closed.",
    help: "Choose another window.",
  };
  host.desktop.windows.pop();
  await page.getByRole("button", { name: "Borrow here" }).click();
  await expect(page.getByRole("alert")).toContainText("This window closed.");
  await expect(
    page.getByRole("button", { name: "Options for Second project" }),
  ).toHaveCount(0);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    1,
  );
});

test("Remember this placement previews the app, side and share and can be forgotten without moving", async ({
  page,
}) => {
  const host = await open(page);
  const current = host.desktop.windows[0]!;
  current.process = "Notepad";
  Object.assign(current.rect, { x: 1200, width: 720 });
  Object.assign(host.desktop.windows[1]!.rect, { x: 0, width: 1200 });
  const pref = {
    type: "tile",
    neighbor: "arc",
    side: "right",
    share: 0.375,
  };
  Object.assign(current.state, {
    placement_candidate: pref,
    can_pin: true,
    can_stash: true,
  });
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.press("Enter");
  const remember = page.getByRole("button", {
    name: "Remember this placement",
  });
  await expect(remember).toHaveAccessibleDescription(
    /Reopen Notepad to the right of Arc at 37.5% of the split/,
  );
  await remember.focus();
  expect((await remember.boundingBox())!.height).toBeGreaterThanOrEqual(32);
  await page.screenshot({
    path: "../../target/settings-polish/remember-placement.png",
    animations: "disabled",
  });
  Object.assign(current.state, { remembered_placement: pref });
  await remember.press("Enter");
  await expect(options).toBeFocused();
  await options.press("Enter");
  await expect(remember).toHaveCount(0);
  const forget = page.getByRole("button", { name: "Forget placement" });
  await expect(forget).toHaveAccessibleDescription(
    /Workspace history stays the same/,
  );
  Object.assign(current.state, { remembered_placement: undefined });
  await forget.click();
  await expect(options).toBeFocused();
  const calls = host.calls.filter((c) => c.method === "window-action");
  expect(calls.map((c) => c.params.action)).toEqual([
    { type: "remember-placement" },
    { type: "forget-placement" },
  ]);
  expect(calls[0]!.params).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    target: {
      id: current.id,
      process_id: current.process_id,
      process_birth: current.process_birth,
    },
    action: { type: "remember-placement" },
  });
});

test("Action search finds remembered placement actions without moving the window", async ({
  page,
}) => {
  const host = await open(page);
  const current = host.desktop.windows[0]!;
  const pref = { type: "float", width: 640, height: 400 };
  Object.assign(current.state, { placement_candidate: pref, floating: true });
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const search = page.getByRole("combobox", { name: "Find an action" });
  await search.fill("remember placement");
  await expect(
    page.getByRole("option", { name: "Remember this placement" }),
  ).toBeVisible();
  Object.assign(current.state, { remembered_placement: pref });
  await search.press("Enter");
  await expect(options).toBeFocused();
  await options.click();
  await search.fill("forget placement");
  await expect(
    page.getByRole("option", { name: "Forget placement" }),
  ).toBeVisible();
  await search.press("Enter");
  await expect
    .poll(() =>
      host.calls
        .filter((c) => c.method === "window-action")
        .map((c) => c.params.action),
    )
    .toEqual([{ type: "remember-placement" }, { type: "forget-placement" }]);
});

test("Remember this placement handles unavailable neighbors and failed updates to a floating size", async ({
  page,
}) => {
  const host = await open(page);
  const current = host.desktop.windows[0]!;
  Object.assign(current.state, {
    remembered_placement: { type: "float", width: 640, height: 400 },
    placement_candidate: { type: "float", width: 900, height: 780 },
    floating: true,
  });
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  await options.click();
  const update = page.getByRole("button", { name: "Update placement" });
  await expect(update).toHaveAccessibleDescription(/900 × 780 pixels/);
  const forget = page.getByRole("button", { name: "Forget placement" });
  await expect(forget).toHaveAccessibleDescription(/640 × 400 pixels/);
  host.methodErrors["window-action"] = {
    code: "stale",
    message: "Another session changed this placement.",
    help: "Restart Moon to load it.",
  };
  Object.assign(current.state, { placement_candidate: undefined });
  await update.click();
  await expect(page.getByRole("alert")).toContainText(
    "Another session changed this placement.",
  );
  await options.click();
  await expect(update).toHaveCount(0);
  await expect(forget).toBeEnabled();
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    1,
  );
});

test("Overview shows both adjusted sizes and explains a size conflict", async ({
  page,
}) => {
  const host = await open(page);
  const [first, second, third] = host.desktop.windows;
  first!.rect = { x: 0, y: 0, width: 720, height: 900 };
  second!.rect = { x: 720, y: 0, width: 480, height: 900 };
  host.desktop.workspaces[0]!.bounds = { x: 0, y: 0, width: 1200, height: 900 };
  Object.assign(first!.state, { tile_minimum: { width: 720, height: 0 } });
  third!.state.floating = true;
  Object.assign(third!, {
    placement: {
      initial_workspace: 2,
      workspace_source: "active-workspace",
      initial_floating: false,
      mode_source: "tiled",
      mode_change: "placement-refused",
      size_conflict: {
        requested: { width: 480, height: 900 },
        observed: { width: 720, height: 900 },
      },
    },
  });
  await navigate(page, "Overview");
  await expect(
    page.getByText("Code · 720 × 900 px", { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText("Arc · 480 × 900 px", { exact: true }),
  ).toBeVisible();
  const dialog = page.getByRole("dialog");
  const show = async (title: string) => {
    await page
      .getByRole("button", { name: `Options for ${title}` })
      .press("Enter");
    await dialog
      .getByText("Why this window is here", { exact: true })
      .press("Enter");
  };
  await show("Project notes");
  await expect(dialog.getByText(/needs at least 720 px wide/)).toBeVisible();
  await expect(dialog.getByText("Size conflict")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await show("Second project");
  await expect(dialog.getByText("Size conflict")).toBeVisible();
  await expect(
    dialog.getByText(/720 × 900 px for a 480 × 900 px tile/),
  ).toBeVisible();
  await page.screenshot({
    path: "../../target/settings-polish/size-conflict.png",
    animations: "disabled",
  });
});

test("Jump labels only the tab that matched the filter, even while inactive", async ({
  page,
}) => {
  const host = await open(page);
  const [selected, hidden] = host.desktop.windows;
  Object.assign(selected!.state, {
    tab: { group: selected!.id, index: 0, selected: true },
  });
  Object.assign(hidden!.state, {
    tab: { group: selected!.id, index: 1, selected: false },
    can_drop: false,
    visible: false,
  });
  await navigate(page, "Overview");
  await page.getByLabel("Find an app or window").fill("Research");
  await page.getByRole("button", { name: "Jump", exact: true }).click();
  const keys = page.getByRole("tablist").locator(".jump-key");
  await expect(keys).toHaveCount(1);
  await expect(keys).toBeVisible();
  await page.keyboard.press("a");
  await expect
    .poll(() =>
      host.calls
        .filter((c) => c.method === "window-action")
        .map((c) => c.params.target),
    )
    .toEqual([
      {
        id: hidden!.id,
        process_id: hidden!.process_id,
        process_birth: hidden!.process_birth,
      },
    ]);
});

test("Group with keeps one tile, exposes selected tabs and supports manual keyboard activation", async ({
  page,
}) => {
  const host = await open(page);
  const editor = host.desktop.windows[0]!;
  const browser = host.desktop.windows[1]!;
  const terminal = host.desktop.windows[2]!;
  Object.assign(terminal, {
    workspace: "1",
    title: "Build log",
    process: "Terminal",
    rect: { ...browser.rect },
  });
  host.desktop.workspaces[0]!.windows = 3;
  host.desktop.workspaces[1]!.windows = 0;
  for (const item of [editor, browser, terminal])
    Object.assign(item.state, { can_group: true, visible: true });
  await navigate(page, "Overview");
  const model = (active: typeof terminal) => {
    editor.state.focused = false;
    for (const [index, member] of [browser, terminal].entries()) {
      const selected = member === active;
      Object.assign(member.state, {
        visible: selected,
        focused: selected,
        can_drop: selected,
        can_group: selected,
        can_stash: selected,
        can_pin: selected,
        tab: { group: browser.id, index, selected },
      });
    }
  };
  await page.getByRole("button", { name: "Options for Build log" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByText("Group with…", { exact: true }).press("Enter");
  await dialog.getByLabel("Window to group with").selectOption(browser.id);
  model(terminal);
  await dialog.getByRole("button", { name: "Group windows" }).press("Enter");
  const strip = page.getByRole("tablist", {
    name: "Windows sharing this tile",
  });
  const first = strip.getByRole("tab", { name: /Research browser/ });
  const last = strip.getByRole("tab", { name: /Build log/ });
  await expect(last).toBeFocused();
  await expect(last).toHaveAttribute("aria-selected", "true");
  await expect(first).toHaveAttribute("aria-selected", "false");
  await expect(page.getByRole("tabpanel", { name: /Build log/ })).toBeVisible();
  await expect(
    page.locator('.workspace-card[data-workspace="1"] .window-preview'),
  ).toHaveCount(2);
  const target = (item: typeof terminal) => ({
    id: item.id,
    process_id: item.process_id,
    process_birth: item.process_birth,
  });
  expect(
    host.calls.filter((c) => c.method === "group-tabs").at(-1)?.params,
  ).toEqual({
    generation: host.desktop.generation,
    revision: host.desktop.revision,
    source: target(terminal),
    target: target(browser),
  });
  await last.press("ArrowRight");
  await expect(first).toBeFocused();
  await expect(last).toHaveAttribute("aria-selected", "true");
  await first.press("End");
  await expect(last).toBeFocused();
  await last.press("Home");
  await expect(first).toBeFocused();
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
  const rect = (await first.boundingBox())!;
  expect(rect.height).toBeGreaterThanOrEqual(32);
  await page.screenshot({
    path: "../../target/settings-polish/tile-tabs.png",
    animations: "disabled",
  });
  model(browser);
  await first.press("Space");
  await expect(first).toHaveAttribute("aria-selected", "true");
  await expect(first).toBeFocused();
  await expect(
    page.getByRole("tabpanel", { name: /Research browser/ }),
  ).toBeVisible();
  const search = page.getByRole("searchbox", { name: "Find an app or window" });
  await search.fill("Build log");
  await search.press("ArrowDown");
  await expect(last).toBeFocused();
  model(terminal);
  await search.press("Enter");
  await expect(last).toHaveAttribute("aria-selected", "true");
  expect(
    host.calls.filter((c) => c.method === "window-action").at(-1)?.params
      .target,
  ).toEqual(target(terminal));
  await search.fill("");
  model(browser);
  await first.click();
  await expect(first).toHaveAttribute("aria-selected", "true");
  model(terminal);
  await last.click();
  await expect(last).toHaveAttribute("aria-selected", "true");
  await expect(last).toBeFocused();
  await page.getByRole("button", { name: "Options for Build log" }).click();
  await expect(
    dialog.getByText("Swap or split tiles", { exact: true }),
  ).toBeVisible();
  for (const item of [terminal, browser])
    Object.assign(item.state, {
      tab: undefined,
      visible: true,
      can_drop: true,
    });
  await dialog.getByRole("button", { name: "Remove from group" }).click();
  await expect(strip).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Options for Build log" }),
  ).toBeFocused();
  expect(
    host.calls
      .filter((c) => c.method === "window-action")
      .map((c) => c.params.action),
  ).toEqual([
    { type: "focus" },
    { type: "focus" },
    { type: "focus" },
    { type: "focus" },
    { type: "ungroup" },
  ]);
});

test("Action search opens grouping and hides controls for an inactive tab", async ({
  page,
}) => {
  const host = await open(page);
  const [editor, browser] = host.desktop.windows;
  Object.assign(editor!.state, { can_group: true });
  Object.assign(browser!.state, { can_group: true });
  await navigate(page, "Overview");
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  const search = page.getByRole("combobox", { name: "Find an action" });
  await search.fill("group windows");
  await search.press("Enter");
  await expect(page.getByLabel("Window to group with")).toBeFocused();
  expect(host.calls.filter((c) => c.method === "group-tabs")).toHaveLength(0);
  await page.getByRole("button", { name: "Group windows" }).click();
  await expect
    .poll(() => host.calls.filter((c) => c.method === "group-tabs").length)
    .toBe(1);
  await expect(
    page.getByRole("button", { name: "Options for Project notes" }),
  ).toBeFocused();
  Object.assign(editor!.state, {
    can_group: false,
    tab: { group: editor!.id, index: 0, selected: false },
  });
  await page.getByRole("button", { name: "Refresh windows" }).click();
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await search.fill("move window");
  await expect(page.getByRole("option", { name: "Move window" })).toHaveCount(
    0,
  );
  await search.fill("float window");
  await expect(page.getByRole("option", { name: "Float window" })).toHaveCount(
    0,
  );
  await search.fill("remove from group");
  await expect(
    page.getByRole("option", { name: "Remove from group" }),
  ).toBeVisible();
});

test("Group with never retries a stale destination and stays off unavailable tiles", async ({
  page,
}) => {
  const host = await open(page);
  const [editor, browser] = host.desktop.windows;
  Object.assign(editor!.state, { can_group: true });
  Object.assign(browser!.state, { can_group: true });
  await navigate(page, "Overview");
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await page.getByText("Group with…", { exact: true }).click();
  host.methodErrors["group-tabs"] = {
    code: "stale",
    message: "That window closed.",
    help: "Choose another tile.",
  };
  host.desktop.windows.splice(1, 1);
  await page.getByRole("button", { name: "Group windows" }).click();
  await expect(page.getByRole("alert")).toContainText("That window closed.");
  await expect(
    page.getByRole("button", { name: "Options for Research browser" }),
  ).toHaveCount(0);
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await expect(page.getByText("Group with…", { exact: true })).toHaveCount(0);
  expect(host.calls.filter((c) => c.method === "group-tabs")).toHaveLength(1);
});

test("A minimized tab hands keyboard focus to its selected sibling after a stale swap", async ({
  page,
}) => {
  const host = await open(page);
  const [editor, browser] = host.desktop.windows;
  const group = editor!.id;
  Object.assign(editor!.state, { tab: { group, index: 0, selected: true } });
  Object.assign(browser!.state, {
    tab: { group, index: 1, selected: false },
    can_drop: false,
    visible: false,
  });
  await navigate(page, "Overview");
  await page
    .getByRole("button", { name: "Options for Project notes" })
    .press("Enter");
  await page.getByText("Swap or split tiles", { exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Apply layout" }),
  ).toBeEnabled();
  Object.assign(editor!.state, {
    tab: { group, index: 0, selected: false },
    focused: false,
    visible: false,
    can_drop: false,
    suspended: true,
  });
  Object.assign(browser!.state, {
    tab: { group, index: 1, selected: true },
    focused: true,
    visible: true,
    can_drop: true,
  });
  host.desktop.revision = "571";
  await page.evaluate(() =>
    (window as unknown as { moonActivated(): void }).moonActivated(),
  );
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(
    page.getByRole("tab", { selected: true, name: /Research browser/ }),
  ).toBeFocused();
  expect(drops(host, false)).toHaveLength(0);
  expect(host.calls.filter((c) => c.method === "window-action")).toHaveLength(
    0,
  );
});

test("Swap preview matches both pointer and keyboard maps on different displays and Escape clears both", async ({
  page,
}) => {
  const host = await open(page);
  const target = host.desktop.windows[2]!;
  Object.assign(target.rect, { x: -1080, y: 150, width: 800, height: 750 });
  host.desktop.workspaces[1]!.bounds = {
    x: -1280,
    y: 0,
    width: 1280,
    height: 1000,
  };
  await navigate(page, "Overview");
  const move = await beginTileDrag(page, "Second project");
  await move(0.5, 0.5);
  const fill = page.locator(".swap-incoming");
  const back = page.locator(".tile-return");
  await expect(back).toBeVisible();
  const pair = async () =>
    page.locator(".tile-return,.swap-incoming").evaluateAll((markers) =>
      markers
        .map((marker) => {
          const node = marker as HTMLElement,
            style = node.style;
          return [
            node.closest<HTMLElement>("[data-workspace]")?.dataset.workspace,
            style.left,
            style.top,
            style.width,
            style.height,
            node.classList.contains("tile-return")
              ? getComputedStyle(node).borderLeftStyle
              : getComputedStyle(node).outlineStyle,
          ];
        })
        .sort(),
    );
  const pointer = await pair();
  expect(pointer).toEqual([
    ["1", "0%", "0%", "50%", "100%", "dashed"],
    ["2", "15.625%", "15%", "62.5%", "75%", "solid"],
  ]);
  await expect(back).toContainText("Second project");
  await expect(fill).toContainText("Project notes");
  await expect(page.locator(".window-drag-ghost")).toHaveText(
    "Swap with Second project",
  );
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(
    page.locator(".tile-landing,.tile-return,.swap-covered"),
  ).toHaveCount(0);
  expect(drops(host, false)).toHaveLength(0);
  await page
    .getByRole("button", { name: "Options for Project notes" })
    .press("Enter");
  await page.getByText("Swap or split tiles", { exact: true }).press("Enter");
  await page.getByLabel("Destination tile").selectOption(target.id);
  await expect(page.getByRole("dialog").getByRole("status")).toHaveText(
    "Project notes moves to the filled tile on workspace 2 (800 × 750). Second project moves to the outlined tile on workspace 1 (960 × 1080).",
  );
  expect(await pair()).toEqual(pointer);
  const apply = page.getByRole("button", { name: "Apply layout" });
  await apply.focus();
  await page.screenshot({
    path: "../../target/settings-polish/swap-displays.png",
    animations: "disabled",
  });
  await apply.press("Enter");
  await expect.poll(() => drops(host, false).length).toBe(1);
  expect(drops(host, false)[0]!.params).toEqual({
    ...drops(host, true).at(-1)!.params,
    preview: false,
  });
  await expect(page.locator(".tile-return,.swap-covered")).toHaveCount(0);
});

test("Swap preview blocks an incomplete pair and refuses a stale target without replay", async ({
  page,
}) => {
  const host = await open(page);
  host.legacyDrop = true;
  await navigate(page, "Overview");
  const options = page.getByRole("button", {
    name: "Options for Project notes",
  });
  const placement = page.getByText("Swap or split tiles", { exact: true });
  const apply = page.getByRole("button", { name: "Apply layout" });
  await options.click();
  await placement.click();
  await expect(page.getByRole("dialog").getByRole("status")).toContainText(
    "could not preview both tiles",
  );
  await expect(apply).toBeDisabled();
  await page.keyboard.press("Escape");
  host.legacyDrop = false;
  await options.click();
  await placement.click();
  await expect(page.locator(".tile-return")).toBeVisible();
  await expect(page.getByRole("dialog").getByRole("status")).toHaveText(
    "On workspace 1, Project notes takes the right tile (960 × 1080, filled). Research browser takes the left tile (960 × 1080, outlined).",
  );
  await expect(apply).toBeEnabled();
  host.methodErrors["tile-drop"] = {
    code: "stale",
    message: "The destination closed.",
    help: "Select another tile.",
  };
  host.desktop.windows.splice(1, 1);
  host.desktop.windows[0]!.rect.width = 1920;
  await apply.click();
  await expect(page.getByRole("alert")).toContainText(
    "The destination closed.",
  );
  await expect(
    page.locator(".tile-landing,.tile-return,.swap-covered"),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Arrange Research browser" }),
  ).toHaveCount(0);
  expect(drops(host, false)).toHaveLength(1);
});

test("Swap preview never commits an unseen destination on a quick release", async ({
  page,
}) => {
  const host = await open(page, {}, { startPage: "Overview" });
  let release!: () => void;
  host.tilePreviewGate = new Promise((resolve) => {
    release = resolve;
  });
  const move = await beginTileDrag(page, "Research browser");
  await move(0.5, 0.5);
  await expect(page.locator(".window-drag-ghost")).toHaveText("Checking swap…");
  await page.mouse.up();
  await expect(page.getByText(/Swap canceled/)).toBeVisible();
  expect(drops(host, false)).toHaveLength(0);
  host.legacyDrop = true;
  release();
  await expect(
    page.locator(".tile-landing,.tile-return,.swap-covered"),
  ).toHaveCount(0);
  await page.getByRole("button", { name: "Options for Project notes" }).click();
  await page.getByText("Swap or split tiles", { exact: true }).click();
  await expect(page.getByRole("dialog").getByRole("status")).toContainText(
    "could not preview both tiles",
  );
  expect(drops(host, false)).toHaveLength(0);
});
