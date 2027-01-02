import { jumpButton, type JumpTarget } from "./jump";
type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Obj = { [key: string]: Json };
type Path = (string | number)[];
type Edit =
  { op: "set"; path: Path; value: Json } | { op: "reset"; path: Path };
type Snapshot = {
  source: string | null;
  config: Obj;
  overrides: Obj;
  defaults: Obj;
  schema: Obj;
};
type Loaded = {
  snapshot: Snapshot;
  path: string;
  version: string;
  runtime: {
    running: boolean;
    unavailable?: boolean;
    message: string;
    stats?: Obj;
  };
};
type LiveShortcuts = {
  hook_enabled: boolean;
  mode: string;
  paused: boolean;
  emergency: string;
  emergency_enabled?: boolean;
  game_focused?: boolean;
  bindings: { chord: string; commands: string[] }[];
};
type Overview = {
  managed_windows: number;
  active_workspace: string | null;
  workspaces: { name: string; windows: number; active: boolean }[];
};
type ApplicationState = {
  state:
    | "loaded"
    | "paused"
    | "suspended"
    | "pending"
    | "unavailable"
    | "other-config"
    | "changed"
    | "failed";
  message: string;
};
type Reply = {
  id: number;
  ok: boolean;
  result?: unknown;
  error?: { code?: string; message: string; help?: string };
};
class HostError extends Error {
  constructor(
    readonly code: string | undefined,
    message: string,
  ) {
    super(message);
  }
}
declare global {
  interface Window {
    ipc?: { postMessage(message: string): void };
    moonStartPage?: "General" | "Shortcuts" | "Overview";
    moonStartError?: string | null;
    moonReceive: (reply: Reply) => void;
    moonCloseRequested: () => void;
    moonActivated: () => void;
    moonPreviewChanged: () => void;
  }
}
let sequence = 0;
const pending = new Map<
  number,
  {
    resolve(value: unknown): void;
    reject(reason: Error): void;
    timer?: ReturnType<typeof setTimeout>;
  }
>();
window.moonReceive = (reply) => {
  const call = pending.get(reply.id);
  if (!call) return;
  clearTimeout(call.timer);
  pending.delete(reply.id);
  reply.ok
    ? call.resolve(reply.result)
    : call.reject(
        new HostError(
          reply.error?.code,
          [reply.error?.message || "Something went wrong.", reply.error?.help]
            .filter(Boolean)
            .join(" "),
        ),
      );
};
async function request<T>(method: string, params: unknown = {}): Promise<T> {
  if (!window.ipc)
    throw new Error(
      "Open Moon Settings from the Start menu to change your settings.",
    );
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const message = JSON.stringify({ id, method, params });
    if (new TextEncoder().encode(message).length > 4 * 1024 * 1024) {
      reject(
        new Error(
          "This change is too large to save in Settings. Reduce the configuration size and try again.",
        ),
      );
      return;
    }
    // A save may have reached disk before its reply. Keep the draft locked
    // until the native host confirms the outcome.
    const timer = [
      "save",
      "start-moon",
      "library-import-file",
      "library-export-file",
      "pick-workspace-app",
      "location-current",
      // The native worker bounds the download and waits for Setup to commit.
      "update-install",
    ].includes(method)
      ? undefined
      : setTimeout(
          () => {
            pending.delete(id);
            reject(
              new Error("Moon is taking longer than expected. Try again."),
            );
          },
          ["location-search", "update-check"].includes(method) ? 30000 : 20000,
        );
    pending.set(id, { resolve: (value) => resolve(value as T), reject, timer });
    try {
      window.ipc!.postMessage(message);
    } catch (error) {
      pending.delete(id);
      clearTimeout(timer);
      reject(error);
    }
  });
}
const object = (value: Json | undefined): Obj =>
  value && !Array.isArray(value) && typeof value === "object" ? value : {};
const array = (value: Json | undefined): Json[] =>
  Array.isArray(value) ? value : [];
const clone = <T>(value: T): T => structuredClone(value);
function get(root: Json, path: Path): Json {
  let value: Json | undefined = root;
  for (const key of path) value = (value as Obj)?.[key];
  return value ?? null;
}
function put(root: Obj, path: Path, value: Json): void {
  let cursor = root;
  for (let i = 0; i < path.length - 1; i++) {
    const key = path[i]!;
    cursor[key] ??= typeof path[i + 1] === "number" ? [] : {};
    cursor = cursor[key] as Obj;
  }
  cursor[path.at(-1)!] = clone(value);
}
function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className = "",
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}
function button(
  label: string,
  action: () => void | Promise<void>,
  className = "",
): HTMLButtonElement {
  const node = el("button", className, label);
  node.type = "button";
  node.addEventListener("click", () => {
    void Promise.resolve().then(action).catch(showError);
  });
  return node;
}
const pageIcons = {
  Overview: "M3 4h18v13H3zM8 20h8M12 17v3M6 7h7v7H6zM15 7h3v7h-3z",
  General: "M5 6h14M5 12h14M5 18h14M9 3v6M15 9v6M10 15v6",
  Appearance:
    "M12 3a9 9 0 1 0 9 9c0-2-2-2-4-2h-2a2 2 0 0 1-2-2V5c0-1-1-2-1-2ZM7 9h.01M7 14h.01M11 17h.01",
  Bar: "M3 5h18v5H3zM6 7.5h2M11 7.5h2M16 7.5h2M3 14h18v6H3z",
  Workspaces: "M3 4h8v7H3zM14 4h7v7h-7zM3 14h8v7H3zM14 14h7v7h-7z",
  Shortcuts:
    "M3 6h18v13H3zM6 10h.01M10 10h.01M14 10h.01M18 10h.01M6 14h.01M9 16h8M18 14h.01",
  Rules: "M4 5h6v6H4zM14 14h6v6h-6zM10 8h7v6M7 11v6h7",
  Advanced: "M7 4 3 8l4 4M17 12l4 4-4 4M14 3l-4 18",
  Update:
    "M20 10a8 8 0 0 0-14-3L3 10m0-6v6h6m-5 4a8 8 0 0 0 14 3l3-3m0 6v-6h-6",
  About: "M12 11v6M12 7h.01M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z",
};
const icons: Record<string, string> = {
  ...pageIcons,
  search: "M17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Zm-2 5 6 6",
  check: "m5 12 4 4L19 6",
  arrow: "m9 5 7 7-7 7",
  external:
    "M13 4h7v7m0-7L10 14m-1-9H5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1v-4",
  file: "M5 3h9l5 5v13H5zM14 3v6h5M9 13h6M9 17h4",
  book: "M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14",
};
function icon(name: string): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  const p = document.createElementNS(svg.namespaceURI, "path");
  p.setAttribute("d", icons[name] ?? icons.About!);
  svg.append(p);
  return svg;
}
function mark(): HTMLImageElement {
  const image = el("img");
  image.src = "/moon.svg";
  image.alt = "";
  image.className = "moon-mark";
  return image;
}

const pages = Object.keys(pageIcons);
const descriptions: Record<string, string> = {
  Overview:
    "Find and arrange windows across workspaces. Changes take effect immediately.",
  General: "Choose how Moon starts, moves windows and manages focus.",
  Appearance: "Preview your desktop theme, bar and window borders.",
  Bar: "Choose which items appear on the bar, their order and what they do.",
  Workspaces:
    "Set workspace names, icons, monitors and apps to open on switch.",
  Shortcuts: "Find active shortcuts or edit your saved key bindings.",
  Rules: "Moon applies your personal rules after its built-in rules.",
  Advanced: "Edit bar colors, monitor overrides and automation.",
};
let loaded: Loaded;
let settingsAvailable = false;
let draft: Obj;
let edits: Edit[] = [];
const standaloneOverview = window.moonStartPage === "Overview";
let active =
  window.moonStartPage === "Shortcuts" || window.moonStartPage === "Overview"
    ? window.moonStartPage
    : "General";
let busy = false;
let busyLabel = "Saving your changes…";
const invalidFields = new Map<string, string>();
const fieldPages = new Map<string, string>();
let confirmationOpen = false;
let errorMessage: string | undefined;
let search = "";
let root = document.querySelector<HTMLDivElement>("#app")!;
let content: HTMLElement;
let footer: HTMLElement;
let status: HTMLElement;
let nav: HTMLElement;
let errorBox: HTMLElement;
let undoDraft:
  { draft: Obj; edits: Edit[]; invalid: [string, string][] } | undefined;
let application: ApplicationState | undefined;
let checkingApplication = false;
let applicationTimer: ReturnType<typeof setTimeout> | undefined;
let shortcuts: LiveShortcuts | undefined;
let shortcutsError: string | undefined;
let shortcutsLoading = false;
let shortcutFilter = "";
let shortcutPanel: HTMLElement | undefined;
let overview: Overview | null | undefined;
let overviewError: string | undefined;
let overviewLoading = false;
let overviewPanel: HTMLElement | undefined;
let toastTimer: ReturnType<typeof setTimeout> | undefined;
function toast(message: string): void {
  document.querySelector(".toast")?.remove();
  clearTimeout(toastTimer);
  const n = el("div", "toast", message);
  n.setAttribute("role", "status");
  document.body.append(n);
  toastTimer = setTimeout(() => n.remove(), 6000);
}
function showError(error: unknown): void {
  const message = error instanceof Error ? error.message : String(error);
  errorMessage = message;
  const modal = document.querySelector<HTMLDialogElement>("dialog[open]");
  if (modal) {
    let notice = modal.querySelector<HTMLDivElement>(".dialog-error");
    if (!notice) {
      notice = el("div", "notice error dialog-error");
      notice.setAttribute("role", "alert");
      notice.tabIndex = -1;
      modal.prepend(notice);
    }
    notice.textContent = message;
    notice.focus();
  } else if (errorBox) {
    errorBox.textContent = message;
    errorBox.hidden = false;
    errorBox.focus();
  } else {
    root.replaceChildren(
      el("div", "notice error", message),
      button("Try again", boot),
    );
  }
}
function updateFooterVisibility(): void {
  if (footer)
    footer.hidden =
      ((standaloneOverview && active === "Overview") ||
        active === "About" ||
        active === "Update") &&
      !search &&
      !edits.length &&
      !invalidFields.size &&
      !busy;
}
function updateFooter(): void {
  updateFooterVisibility();
  footer.replaceChildren();
  const label = el("p");
  if (!busy && !invalidFields.size && !edits.length)
    label.append(icon("check"));
  label.append(
    el(
      "strong",
      "",
      busy
        ? busyLabel
        : invalidFields.size
          ? "Fix invalid fields to save"
          : edits.length
            ? "Unsaved changes"
            : "All changes saved",
    ),
  );
  const actions = el("div", "actions");
  if (invalidFields.size) {
    const review = button("Review errors", reviewErrors, "quiet");
    review.disabled = busy;
    actions.append(review);
  }
  const discard = button("Discard", discardChanges);
  discard.disabled = (!edits.length && !invalidFields.size) || busy;
  const apply = button("Save changes", save, "primary");
  apply.disabled = !edits.length || busy || invalidFields.size > 0;
  const reload = button("Reload", reloadSettings, "quiet");
  reload.title = "Reload saved settings from disk";
  reload.disabled = busy;
  const undo = button("Undo", undoLastChange, "quiet");
  undo.title = "Undo the last draft change";
  undo.setAttribute("aria-label", "Undo last change");
  undo.disabled = !undoDraft || busy;
  actions.append(undo, reload, discard, apply);
  footer.append(label, actions);
}
function reviewErrors(): void {
  const key = invalidFields.keys().next().value;
  if (!key) return;
  switchPage(fieldPages.get(key) ?? "Advanced");
  const input = Array.from(
    content.querySelectorAll<HTMLElement>("[data-field-path]"),
  ).find((node) => node.dataset.fieldPath === key);
  if (input) {
    const details = input.closest("details");
    if (details) details.open = true;
    input.focus();
  }
}
function rememberDraft(): void {
  // One checkpoint only: memory is bounded by the current editable document.
  undoDraft = {
    draft: clone(draft),
    edits: clone(edits),
    invalid: [...invalidFields],
  };
}
function undoLastChange(): void {
  if (!undoDraft || busy || confirmationOpen) return;
  const previous = undoDraft;
  undoDraft = undefined;
  draft = previous.draft;
  edits = previous.edits;
  invalidFields.clear();
  for (const [key, value] of previous.invalid) invalidFields.set(key, value);
  errorMessage = undefined;
  renderPage();
  updateFooter();
  content.querySelector<HTMLElement>("h1")?.focus();
  toast("Undid the last draft change. Saved settings are unchanged.");
}
function clearInvalidFields(path: Path): void {
  for (const key of invalidFields.keys()) {
    const invalidPath = JSON.parse(key) as Path;
    if (path.every((part, index) => part === invalidPath[index]))
      invalidFields.delete(key);
  }
}
function stage(path: Path, value: Json): void {
  if (JSON.stringify(value) !== JSON.stringify(get(draft, path)))
    rememberDraft();
  applyDraft(path, value);
}
function applyDraft(path: Path, value: Json): void {
  put(draft, path, value);
  clearInvalidFields(path);
  queueEdit(path, value);
  updateFooter();
}
function queueEdit(path: Path, value: Json): void {
  const ancestor = edits.findLast(
    (e) => e.path.length < path.length && e.path.every((p, i) => p === path[i]),
  );
  if (ancestor?.op === "set") {
    const parentPath = ancestor.path;
    edits = edits.filter((e) => e !== ancestor);
    queueEdit(parentPath, get(draft, parentPath));
    return;
  }
  edits = edits.filter((e) => !path.every((p, i) => p === e.path[i]));
  const baseline =
    ancestor?.op === "reset"
      ? loaded.snapshot.defaults
      : loaded.snapshot.config;
  // The editor writes only personal rules. Comparing them to the merged
  // list would leave a pending edit after a checkbox is toggled twice.
  const prior =
    path.length === 1 && path[0] === "rules"
      ? array(loaded.snapshot.overrides.rules)
      : get(baseline, path);
  if (JSON.stringify(value) !== JSON.stringify(prior))
    edits.push(
      value === null
        ? { op: "reset", path }
        : { op: "set", path, value: clone(value) },
    );
}
function resetField(path: Path): void {
  rememberDraft();
  edits = edits.filter((e) => !path.every((p, i) => p === e.path[i]));
  edits.push({ op: "reset", path });
  const fallback = get(loaded.snapshot.defaults, path);
  if (path[0] === "bindings" && path.length === 2 && fallback === null)
    delete object(draft.bindings)[path[1]!];
  else put(draft, path, fallback);
  if (path[0] === "workspaces") {
    const removed = orphanedLaunches(fallback);
    if (removed.length)
      applyDraft(
        ["workspace-launch"],
        workspaceLaunches().filter((row) => !removed.includes(row)),
      );
  }
  clearInvalidFields(path);
  updateFooter();
  renderPage();
}
async function confirmAction(
  title: string,
  text: string,
  accept: string,
  destructive = false,
): Promise<boolean> {
  if (confirmationOpen) return false;
  finishWindowDrag();
  clearPreviews();
  confirmationOpen = true;
  return new Promise((resolve) => {
    const dialog = el("dialog");
    dialog.setAttribute("aria-labelledby", "dialog-title");
    const heading = el("h2", "", title);
    heading.id = "dialog-title";
    const description = el("p", "", text);
    description.id = "dialog-description";
    dialog.setAttribute("aria-describedby", description.id);
    const actions = el("div", "actions");
    const finish = (value: boolean) => {
      confirmationOpen = false;
      dialog.close();
      dialog.remove();
      schedulePreviews();
      resolve(value);
    };
    const cancel = button("Cancel", () => finish(false));
    actions.append(
      cancel,
      button(accept, () => finish(true), destructive ? "danger" : "primary"),
    );
    dialog.append(heading, description, actions);
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish(false);
    });
    document.body.append(dialog);
    dialog.showModal();
    cancel.focus();
  });
}
async function discardChanges(): Promise<void> {
  if (
    (edits.length || invalidFields.size) &&
    !(await confirmAction(
      "Discard your changes?",
      "Your saved settings will stay as they are.",
      "Discard changes",
      true,
    ))
  )
    return;
  draft = clone(loaded.snapshot.config);
  edits = [];
  undoDraft = undefined;
  invalidFields.clear();
  errorMessage = undefined;
  errorBox.hidden = true;
  renderPage();
  updateFooter();
}
async function reloadSettings(): Promise<void> {
  if (busy) return;
  if (
    (edits.length || invalidFields.size) &&
    !(await confirmAction(
      "Reload saved settings?",
      "This discards your draft and reads the latest settings from disk.",
      "Reload settings",
      true,
    ))
  )
    return;
  busy = true;
  busyLabel = "Reloading saved settings…";
  content.inert = true;
  updateFooter();
  try {
    const next = await request<Loaded>("load");
    loaded = next;
    draft = clone(next.snapshot.config);
    edits = [];
    undoDraft = undefined;
    application = undefined;
    clearTimeout(applicationTimer);
    invalidFields.clear();
    errorMessage = undefined;
    renderPage();
    updateStatus();
    toast("Loaded the latest saved settings.");
  } finally {
    busy = false;
    content.inert = false;
    updateFooter();
  }
}

async function save(): Promise<void> {
  if (
    !loaded ||
    busy ||
    confirmationOpen ||
    !edits.length ||
    invalidFields.size
  )
    return;
  const focusedId = document.activeElement?.id;
  const focusedPage = active;
  let failure: unknown;
  busy = true;
  busyLabel = "Saving your changes…";
  content.inert = true;
  updateFooter();
  errorBox.hidden = true;
  try {
    const result = await request<{ data: Loaded; message: string }>("save", {
      expected_source: loaded.snapshot.source,
      edits,
    });
    loaded = result.data;
    draft = clone(loaded.snapshot.config);
    edits = [];
    undoDraft = undefined;
    application = {
      state: "pending",
      message: "Saved on this PC. Checking the active desktop settings…",
    };
    clearTimeout(applicationTimer);
    applicationTimer = setTimeout(() => {
      void checkApplication();
    }, 1200);
    errorMessage = undefined;
    renderPage();
    updateStatus();
    toast(result.message);
  } catch (e) {
    failure = e;
  } finally {
    busy = false;
    content.inert = false;
    updateFooter();
  }
  if (failure) showError(failure);
  else
    (focusedId && active === focusedPage
      ? document.getElementById(focusedId)
      : content.querySelector("h1")
    )?.focus();
}
window.moonCloseRequested = () => {
  if (busy || confirmationOpen) return;
  void (async () => {
    if (
      !busy &&
      ((!edits.length && !invalidFields.size) ||
        (await confirmAction(
          "Leave without saving?",
          "Your changes have not been saved. You can keep editing or discard them and close Settings.",
          "Discard and close",
          true,
        )))
    )
      await request("close");
  })().catch(showError);
};
function statusDot(): HTMLElement {
  const { running, stats } = loaded.runtime;
  const state = !running
    ? ""
    : stats?.paused || stats?.session_suspended
      ? "idle"
      : "running";
  return el("span", `status-dot ${state}`);
}
function updateStatus(): void {
  status.replaceChildren(statusDot(), document.createTextNode(runtimeLabel()));
}
function runtimeLabel(): string {
  if (loaded.runtime.unavailable) return "Moon is unreachable";
  if (loaded.runtime.stats?.session_suspended) return "Session suspended";
  if (loaded.runtime.stats?.paused) return "Moon is paused";
  return loaded.runtime.running ? "Moon is running" : "Moon is not running";
}
function switchPage(name: string): void {
  active = name;
  search = "";
  (document.querySelector("#search") as HTMLInputElement).value = "";
  renderPage();
  refreshVisibleHelp();
  nav
    .querySelector("[aria-current]")
    ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  content.parentElement?.scrollTo(0, 0);
  content.querySelector("h1")?.focus();
}
function pageSections(): HTMLElement[] {
  return Array.from(
    content.querySelectorAll<HTMLElement>(
      ":scope > h2, :scope > .list-card > .list-head > h3, .widget-summary",
    ),
  );
}
function focusSection(target: HTMLElement): void {
  if (target.tagName !== "SUMMARY") target.tabIndex = -1;
  target.focus({ preventScroll: true });
  target.scrollIntoView({ block: "start" });
}
function sectionPicker(): void {
  if (["About", "Update", "Overview"].includes(active)) return;
  const sections = pageSections();
  if (sections.length < 2 || !("showPopover" in HTMLElement.prototype)) return;
  const trigger = el("button", "jump-trigger", "Jump to");
  trigger.type = "button";
  trigger.setAttribute("aria-label", "Jump to section");
  trigger.append(icon("arrow"));
  const list = el("div", "jump-list");
  list.popover = "auto";
  trigger.popoverTargetElement = list;
  for (const target of sections) {
    const title =
      target.querySelector("strong")?.textContent ?? target.textContent;
    list.append(
      button(
        title!,
        () => {
          list.hidePopover();
          focusSection(target);
        },
        "quiet",
      ),
    );
  }
  content.querySelector(".page-heading")!.append(trigger, list);
}
function renderShell(): void {
  root.replaceChildren();
  const shell = el("div", "shell");
  const side = el("aside", "sidebar");
  const brand = el("div", "brand");
  brand.append(mark(), el("strong", "", "moon"), el("span", "", "Settings"));
  const finder = el("div", "finder");
  const find = el("input", "search");
  find.id = "search";
  find.type = "search";
  find.placeholder = "Find a setting";
  find.setAttribute("aria-label", "Find a setting");
  find.addEventListener("input", () => {
    search = find.value;
    renderPage();
    content.parentElement?.scrollTo(0, 0);
  });
  find.addEventListener("keydown", (event) => {
    if (!search) return;
    const first = content.querySelector<HTMLButtonElement>(".search-hit");
    if (event.key === "Enter") first?.click();
    else if (event.key === "ArrowDown" && first) {
      event.preventDefault();
      first.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      switchPage(active);
      find.focus();
    }
  });
  finder.append(icon("search"), find);
  nav = el("nav", "nav");
  nav.setAttribute("aria-label", "Settings pages");
  pages.forEach((page) => {
    if (page === "Update") nav.append(el("hr"));
    const b = button(page, () => switchPage(page));
    b.prepend(icon(page));
    b.dataset.page = page;
    nav.append(b);
  });
  status = el("div", "sidebar-foot");
  side.append(brand, finder, nav, status);
  const main = el("main", "main");
  const scroll = el("div", "scroll");
  content = el("div", "page");
  scroll.append(content);
  footer = el("footer", "savebar");
  main.append(scroll, footer);
  shell.append(side, main);
  root.append(shell);
  scroll.addEventListener("scroll", schedulePreviews, { passive: true });
  previewObserver?.disconnect();
  previewObserver = new ResizeObserver(schedulePreviews);
  previewObserver.observe(scroll);
  renderPage();
  updateFooter();
  updateStatus();
}
function section(title: string): HTMLElement {
  content.append(el("h2", "", title));
  const card = el("div", "card");
  content.append(card);
  return card;
}
let nextField = 0;
type FieldOptions = {
  type?: "text" | "number" | "checkbox" | "color";
  min?: number;
  minWhenEnabled?: number;
  max?: number;
  step?: "any";
  choices?: string[];
  placeholder?: string;
};
function field(
  parent: HTMLElement,
  label: string,
  detail: string,
  path: Path,
  options: FieldOptions = {},
): void {
  const row = el("div", "row");
  const copy = el("div", "copy");
  const title = el("label", "", label);
  const id = `field-${++nextField}`;
  title.htmlFor = id;
  copy.append(title);
  const desc = el("div", "description", detail);
  desc.id = `${id}-hint`;
  if (detail) copy.append(desc);
  const control = el("div", "control");
  const value = get(draft, path);
  const input = options.choices ? el("select") : el("input");
  input.id = id;
  const fieldKey = JSON.stringify(path);
  input.dataset.fieldPath = fieldKey;
  fieldPages.set(fieldKey, active);
  input.setAttribute("aria-describedby", desc.id);
  if (input instanceof HTMLSelectElement)
    options.choices!.forEach((option) => {
      const node = el("option", "", option[0]!.toUpperCase() + option.slice(1));
      node.value = option;
      input.append(node);
    });
  else {
    input.type = options.type ?? "text";
    if (input.type === "checkbox") {
      input.checked = value === true;
      input.setAttribute("role", "switch");
    }
    if (options.min !== undefined) input.min = String(options.min);
    if (options.max !== undefined) input.max = String(options.max);
    if (options.step !== undefined) input.step = options.step;
    input.placeholder = options.placeholder ?? "";
    if (input.type === "number") input.required = true;
  }
  if (!(input instanceof HTMLInputElement && input.type === "checkbox"))
    input.value = value === null ? "" : String(value);
  const validateRange = () => {
    if (!(input instanceof HTMLInputElement) || !options.minWhenEnabled) return;
    const width = input.valueAsNumber;
    input.setCustomValidity(
      width > 0 && width < options.minWhenEnabled
        ? `Enter 0 for no limit or at least ${options.minWhenEnabled} logical pixels.`
        : "",
    );
  };
  if (invalidFields.has(fieldKey)) {
    input.value = invalidFields.get(fieldKey)!;
    validateRange();
    input.setAttribute("aria-invalid", "true");
    if (input instanceof HTMLInputElement)
      desc.textContent = input.validationMessage;
  }
  input.addEventListener("input", () => {
    rememberDraft();
    validateRange();
    if (input instanceof HTMLInputElement && !input.checkValidity()) {
      invalidFields.set(JSON.stringify(path), input.value);
      input.setAttribute("aria-invalid", "true");
      desc.textContent = input.validationMessage;
      updateFooter();
      return;
    }
    invalidFields.delete(JSON.stringify(path));
    input.removeAttribute("aria-invalid");
    desc.textContent = detail;
    const v =
      input instanceof HTMLInputElement && input.type === "checkbox"
        ? input.checked
        : options.type === "number"
          ? Number(input.value)
          : input.value;
    applyDraft(path, v);
    if (active === "Appearance") updatePreview();
  });
  control.append(input);
  if (
    path[0] === "borders" &&
    ["focused", "focused-end", "unfocused"].includes(String(path[1]))
  ) {
    const picker = el("input");
    picker.type = "color";
    picker.value = resolveColor(value, "#d17a4f");
    picker.setAttribute("aria-label", `Choose ${label.toLowerCase()}`);
    picker.addEventListener("input", () => {
      input.value = picker.value;
      stage(path, picker.value);
      updatePreview();
    });
    control.append(picker);
  }
  row.append(copy, control);
  parent.append(row);
}
function simple(
  label: string,
  value: Json,
  changed: (value: string) => void,
  options: {
    wide?: boolean;
    multiline?: boolean;
    placeholder?: string;
    type?: string;
  } = {},
): HTMLLabelElement {
  const node = el("label", options.wide ? "wide" : "", label);
  const input = options.multiline ? el("textarea") : el("input");
  if (input instanceof HTMLInputElement) input.type = options.type ?? "text";
  input.value = value === null ? "" : String(value);
  input.placeholder = options.placeholder ?? "";
  input.addEventListener("input", () => changed(input.value));
  node.append(input);
  return node;
}
function resetButton(parent: HTMLElement, label: string, path: Path): void {
  parent.append(
    button(
      label,
      async () => {
        if (
          await confirmAction(
            "Restore the defaults?",
            path[0] === "workspaces" &&
              orphanedLaunches(loaded.snapshot.defaults.workspaces).length
              ? "This also removes the app lists of workspaces that won’t be restored. Save changes to apply the new draft."
              : "This changes your draft. Save changes when you’re ready to apply it.",
            "Restore defaults",
          )
        )
          resetField(path);
      },
      "quiet",
    ),
  );
}
function readableChord(chord: string): string {
  const names: Record<string, string> = {
    ctrl: "Ctrl",
    control: "Ctrl",
    alt: "Alt",
    shift: "Shift",
    win: "Win",
    super: "Win",
    meta: "Win",
    space: "Space",
    escape: "Esc",
    enter: "Enter",
    left: "←",
    right: "→",
    up: "↑",
    down: "↓",
    oem_question: "/",
    oem_plus: "Plus",
    oem_minus: "Minus",
    oem_comma: ",",
    oem_period: ".",
  };
  return chord
    .split("+")
    .map((key) => names[key.toLowerCase()] ?? key.toUpperCase())
    .join(" + ");
}
const layoutActions = [
  ["undo", "Undo a layout change"],
  ["redo", "Redo a layout change"],
  ["balance", "Balance splits on this workspace"],
  ["cycle-share width", "Cycle tile width through thirds and half"],
  ["cycle-share height", "Cycle tile height through thirds and half"],
  ["focus next", "Focus the next window on this workspace"],
  ["focus previous", "Focus the previous window on this workspace"],
  ["tab next", "Select the next tab in this tile"],
  ["tab previous", "Select the previous tab in this tile"],
  ["pin", "Pin the focused window across workspaces"],
  ["unpin", "Unpin the focused window"],
  ["toggle-pin", "Pin or unpin the focused window"],
  ["scratchpad stash", "Send the focused window to the scratchpad"],
  ["scratchpad show", "Show a scratchpad window"],
  ["scratchpad hide", "Hide the scratchpad window"],
  ["scratchpad release", "Return the scratchpad window to tiling"],
  ["scratchpad toggle", "Show or hide the scratchpad"],
] as const;
function scratchpadNameError(name: string): string {
  return /^[\p{Alphabetic}\p{Number} _-]{1,32}$/u.test(name) &&
    name.trim() === name
    ? ""
    : "Use 1 to 32 letters, numbers, spaces, hyphens or underscores.";
}
function describeCommand(command: string): string {
  const prefix = "scratchpad toggle ";
  if (command.startsWith(prefix) && command.slice(prefix.length).trim())
    return `Show or hide scratchpad “${command.slice(prefix.length).trim()}”`;
  const names: Record<string, string> = {
    ...Object.fromEntries(layoutActions),
    "toggle-direction": "Change the next split direction",
    "toggle-floating": "Switch between floating and tiled",
    "toggle-fullscreen": "Toggle fullscreen",
    "set-floating": "Float this window",
    "set-tiling": "Tile this window",
    pause: "Pause or resume Moon",
    reload: "Reload saved settings",
    exit: "Stop Moon and restore windows",
    restore: "Restore original window positions and stop Moon",
    close: "Close the focused window",
    settings: "Open Settings",
    cheatsheet: "Show or hide the shortcut guide",
  };
  if (names[command]) return names[command]!;
  const words = command.split(/\s+/);
  if (words.length === 2 && words[0] === "focus")
    return `Focus the ${words[1]} window`;
  if (words.length === 2 && words[0] === "move")
    return `Move the window ${words[1]}`;
  if (words.length === 2 && words[0] === "workspace")
    return `Switch to workspace ${words[1]}`;
  if (
    words[0] === "move-to-workspace" &&
    (words.length === 2 || (words.length === 3 && words[2] === "--follow"))
  )
    return `Move to workspace ${words[1]}${words[2] ? " and follow" : ""}`;
  if (words.length === 3 && words[0] === "resize")
    return `Change window ${words[1]} by ${words[2]}`;
  if (words.length === 2 && words[0] === "mode") return `Use ${words[1]} mode`;
  return command; // Custom commands remain exact, with no invented interpretation.
}
function paintShortcuts(): void {
  if (!shortcutPanel?.isConnected) return;
  const guide = document.querySelector<HTMLButtonElement>("#shortcut-guide");
  if (guide)
    guide.disabled =
      !shortcuts ||
      shortcuts.game_focused === true ||
      loaded.runtime.stats?.session_suspended === true;
  const recoveryKey = document.querySelector<HTMLElement>("#recovery-key");
  const recoveryText = document.querySelector<HTMLElement>(
    "#recovery-description",
  );
  if (recoveryKey && recoveryText) {
    const released = shortcuts?.emergency_enabled === false;
    recoveryKey.hidden = released;
    recoveryText.textContent = released
      ? "Game mode passes the emergency shortcut through. Choose Quit moon in the tray to restore your windows."
      : "Restore original window positions and stop Moon:";
  }
  shortcutPanel.replaceChildren();
  const heading = document.querySelector("#shortcut-status-heading");
  if (heading)
    heading.textContent =
      shortcuts?.hook_enabled === false
        ? "Configured shortcuts"
        : "Available now";
  const refresh =
    document.querySelector<HTMLButtonElement>("#refresh-shortcuts");
  if (refresh) refresh.disabled = shortcutsLoading;
  if (shortcutsLoading && !shortcuts) {
    shortcutPanel.append(el("p", "note", "Loading current shortcuts…"));
    return;
  }
  if (!shortcuts) {
    const notice = el(
      "div",
      "notice",
      "Current shortcuts are unavailable. Start Moon, then refresh this list.",
    );
    if (shortcutsError) notice.append(el("div", "note", shortcutsError));
    shortcutPanel.append(notice);
    return;
  }
  shortcutPanel.append(
    el(
      "p",
      shortcuts.hook_enabled ? "note" : "notice",
      `Mode: ${shortcuts.mode}${shortcuts.game_focused ? " · The game receives Moon’s shortcuts." : !shortcuts.hook_enabled ? " · Configured shortcuts are disabled for this Moon session. The recovery shortcut above remains available." : shortcuts.paused ? " · Moon is paused; only the available recovery controls are listed." : " · These shortcuts are active on your desktop now."}`,
    ),
  );
  const terms = shortcutFilter.toLocaleLowerCase().trim().split(/\s+/);
  const entries = shortcuts.bindings.filter(
    ({ chord, commands }) =>
      commands.length > 0 &&
      terms.every((term) =>
        `${chord} ${readableChord(chord)} ${commands.join(" ")} ${commands.map(describeCommand).join(" ")}`
          .toLocaleLowerCase()
          .includes(term),
      ),
  );
  const list = el("div", "card live-shortcuts");
  list.setAttribute("role", "list");
  list.setAttribute(
    "aria-label",
    shortcuts.hook_enabled
      ? "Available shortcuts"
      : "Configured shortcuts (inactive)",
  );
  for (const entry of entries) {
    const row = el("div", "live-shortcut-row");
    row.setAttribute("role", "listitem");
    const actions = el("div");
    for (const command of entry.commands)
      actions.append(el("div", "", describeCommand(command)));
    row.append(el("kbd", "", readableChord(entry.chord)), actions);
    list.append(row);
  }
  if (!entries.length)
    shortcutPanel.append(
      el(
        "div",
        "empty",
        shortcutFilter.trim()
          ? "No current shortcuts match. Try a key, action, or workspace name."
          : shortcuts.game_focused
            ? "Return to a desktop app to use your Moon shortcuts."
            : "No shortcuts are active in this mode. The recovery shortcut above is always available.",
      ),
    );
  else shortcutPanel.append(list);
}
async function refreshShortcuts(): Promise<void> {
  if (shortcutsLoading) return;
  shortcutsLoading = true;
  paintShortcuts();
  try {
    shortcuts = await request<LiveShortcuts>("shortcuts");
    shortcutsError = undefined;
  } catch (error) {
    shortcuts = undefined;
    shortcutsError = error instanceof Error ? error.message : String(error);
  } finally {
    shortcutsLoading = false;
    await syncRuntime(!!shortcuts);
    paintShortcuts();
  }
}
function renderShortcutHelp(parent: HTMLElement): void {
  const heading = el("h2", "", "Available now");
  heading.id = "shortcut-status-heading";
  parent.append(heading);
  const recovery = el("div", "notice");
  const description = el(
    "div",
    "",
    "Restore original window positions and stop Moon:",
  );
  description.id = "recovery-description";
  const recoveryKey = el(
    "kbd",
    "",
    readableChord(shortcuts?.emergency ?? "ctrl+alt+shift+f12"),
  );
  recoveryKey.id = "recovery-key";
  recovery.append(
    el("strong", "", "Always a way back"),
    description,
    recoveryKey,
  );
  const toolbar = el("div", "toolbar live-help-toolbar");
  const search = el("input", "search");
  search.type = "search";
  search.id = "shortcut-search";
  search.placeholder = "Find a shortcut";
  search.setAttribute("aria-label", "Find a shortcut");
  search.value = shortcutFilter;
  search.addEventListener("input", () => {
    shortcutFilter = search.value;
    paintShortcuts();
  });
  const refresh = button("Refresh", refreshShortcuts);
  refresh.id = "refresh-shortcuts";
  refresh.setAttribute("aria-label", "Refresh current shortcuts");
  toolbar.append(search, refresh);
  shortcutPanel = el("div");
  parent.append(recovery, toolbar, shortcutPanel);
  paintShortcuts();
  if (!shortcuts && !shortcutsError && !shortcutsLoading)
    void refreshShortcuts();
}
function renderHelpOnly(error: unknown): void {
  root.replaceChildren();
  const page = el("main", "page help-only");
  page.append(
    mark(),
    el("h1", "", "Shortcuts"),
    el("p", "lead", "Help for the desktop you’re using now."),
  );
  const notice = el(
    "div",
    "notice error",
    "Saved settings could not be opened. Current shortcut help remains available.",
  );
  notice.append(
    el("div", "note", error instanceof Error ? error.message : String(error)),
  );
  errorBox = el("div", "notice error");
  errorBox.hidden = true;
  errorBox.setAttribute("role", "alert");
  errorBox.tabIndex = -1;
  page.append(notice, errorBox);
  root.append(page);
  renderShortcutHelp(page);
  const actions = el("div", "actions");
  actions.append(
    button("Try settings again", boot),
    button("Open configuration", () => request("open-config")),
  );
  page.append(actions);
}
function renderDesktopOnly(error: unknown): void {
  root.replaceChildren();
  const main = el("main", "main desktop-only");
  const scroll = el("div", "scroll");
  content = el("div", "page");
  scroll.append(content);
  main.append(scroll);
  root.append(main);
  content.append(
    mark(),
    el("h1", "", "Overview"),
    el("p", "lead", "Find your windows across workspaces."),
  );
  const notice = el(
    "div",
    "notice error",
    "Saved settings could not be opened. Your live desktop remains available; draft editing is unavailable until settings are repaired.",
  );
  notice.append(
    el("p", "note", error instanceof Error ? error.message : String(error)),
  );
  const actions = el("div", "actions");
  actions.append(
    button("Try settings again", boot),
    button("Open configuration", () => request("open-config")),
  );
  notice.append(actions);
  errorBox = el("div", "notice error");
  errorBox.hidden = true;
  errorBox.setAttribute("role", "alert");
  errorBox.tabIndex = -1;
  content.append(notice, errorBox);
  scroll.addEventListener("scroll", schedulePreviews, { passive: true });
  previewObserver?.disconnect();
  previewObserver = new ResizeObserver(schedulePreviews);
  previewObserver.observe(scroll);
  renderDesktop();
  focusOverview();
}
function focusOverview(): void {
  content
    .querySelector<HTMLElement>(
      desktop === null ? ".start-moon" : "#window-search",
    )
    ?.focus();
}
function paintOverview(): void {
  if (!overviewPanel?.isConnected) return;
  const focused = overviewPanel.querySelector(":focus");
  const expanded = overviewPanel.querySelector("details")?.open ?? false;
  overviewPanel.replaceChildren();
  const refresh = button(
    "",
    () => {
      if (!startingMoon) return refreshOverview();
    },
    "quiet icon-button",
  );
  refresh.append(icon("Update"));
  refresh.title = "Refresh workspace overview";
  refresh.setAttribute("aria-label", "Refresh workspace overview");
  refresh.setAttribute(
    "aria-disabled",
    String(overviewLoading || startingMoon),
  );
  const row = el("div", "row");
  const copy = el("div", "copy");
  row.append(icon("Overview"), copy, refresh);
  overviewPanel.append(row);
  if (overview) {
    const details = el("details");
    details.open = expanded;
    const summary = el("summary");
    summary.append(
      el(
        "strong",
        "",
        `${overview.managed_windows} managed ${overview.managed_windows === 1 ? "window" : "windows"}`,
      ),
    );
    copy.append(details);
    details.append(summary);
    summary.append(
      el(
        "span",
        "description",
        overview.active_workspace === null
          ? "No workspace is active."
          : `Current workspace: ${overview.active_workspace}`,
      ),
    );
    const list = el("ul", "workspace-summary");
    for (const workspace of overview.workspaces.filter((w) => w.windows > 0)) {
      list.append(
        el(
          "li",
          "",
          `${workspace.name}: ${workspace.windows} ${workspace.windows === 1 ? "window" : "windows"}${workspace.active ? " · active workspace" : ""}`,
        ),
      );
    }
    details.append(
      list,
      el(
        "p",
        "note",
        "Moon keeps other workspaces out of view while tiling. Focusing an app brings its workspace back into view.",
      ),
      el(
        "p",
        "note",
        "Overview only shows managed windows. If an app is missing, look for an exclusion under Rules.",
      ),
    );
    if (object(loaded.runtime.stats?.token).ui_access === false)
      copy.append(
        el(
          "p",
          "note",
          "This copy of Moon runs with normal permissions. Windows from administrator apps may remain outside its control.",
        ),
      );
  } else
    copy.append(
      el(
        "p",
        "note",
        overviewLoading
          ? "Reading your current workspaces…"
          : (overviewError ??
              "Start Moon to see your workspaces. You can edit your settings while Moon is stopped."),
      ),
    );
  const actions = el("div", "actions");
  if (overview === null) row.insertBefore(startControls(), refresh);
  actions.append(
    button("Workspace settings", () => switchPage("Workspaces"), "quiet"),
    button("Find a shortcut", () => switchPage("Shortcuts"), "quiet"),
  );
  row.insertBefore(actions, refresh);
  if (focused?.matches(".icon-button")) refresh.focus({ preventScroll: true });
  if (focused?.matches("summary"))
    copy.querySelector("summary")?.focus({ preventScroll: true });
}
async function refreshOverview(): Promise<void> {
  if (overviewLoading) return;
  overviewLoading = true;
  paintOverview();
  try {
    overview = await request<Overview>("overview");
    overviewError = undefined;
    launchError = undefined;
  } catch (error) {
    if (error instanceof HostError && error.code === "stopped") {
      overview = null;
      overviewError = undefined;
    } else {
      overview = undefined;
      overviewError = error instanceof Error ? error.message : String(error);
    }
  } finally {
    overviewLoading = false;
    paintOverview();
  }
  if (!overviewError) await syncRuntime(!!overview);
}
function renderOverview(): void {
  overviewPanel = el("div", "card overview");
  content.append(overviewPanel);
  paintOverview();
  if (overview === undefined && !overviewError && !overviewLoading)
    void refreshOverview();
}
function renderApplicationState(): void {
  content.querySelector(".application-state")?.remove();
  if (!application) return;
  const panel = el(
    "div",
    `notice application-state${application.state === "failed" || application.state === "changed" ? " error" : ""}`,
  );
  panel.setAttribute("role", "status");
  panel.append(el("div", "", application.message));
  if (application.state !== "loaded") {
    const check = button(
      checkingApplication ? "Checking…" : "Check desktop",
      checkApplication,
      "quiet",
    );
    check.disabled = checkingApplication || busy;
    panel.append(check);
  }
  errorBox.after(panel);
}
async function checkApplication(): Promise<void> {
  if (!loaded || checkingApplication) return;
  checkingApplication = true;
  const source = loaded.snapshot.source;
  renderApplicationState();
  try {
    const next = await request<ApplicationState>("application-status", {
      expected_source: source,
    });
    if (loaded.snapshot.source === source) application = next;
  } catch (error) {
    if (loaded.snapshot.source === source)
      application = {
        state: "unavailable",
        message: `Saved on this PC. Could not confirm the desktop settings. ${error instanceof Error ? error.message : String(error)}`,
      };
  } finally {
    checkingApplication = false;
    renderApplicationState();
  }
}
type FrameSize = { width: number; height: number };
function frameSize({ width, height }: FrameSize): string {
  return `${width} × ${height} px`;
}
type SavedPlacement =
  | {
      type: "tile";
      neighbor: string;
      side: "left" | "right" | "up" | "down";
      share: number;
    }
  | { type: "float"; width: number; height: number };

function placementDescription(
  saved: SavedPlacement,
  app: string,
  snapshot: Desktop,
): string {
  if (saved.type === "float")
    return `Reopen ${app} at ${saved.width} × ${saved.height} pixels.`;
  const side = {
    left: "to the left of",
    right: "to the right of",
    up: "above",
    down: "below",
  }[saved.side];
  const neighbor =
    snapshot.windows.find(
      (w) => w.process.toLowerCase().replace(/\.exe$/, "") === saved.neighbor,
    )?.process ?? saved.neighbor;
  return `Reopen ${app} ${side} ${neighbor} at ${Math.round(saved.share * 1000) / 10}% of the split.`;
}
function samePlacement(a: SavedPlacement, b: SavedPlacement): boolean {
  if (a.type === "float")
    return b.type === "float" && a.width === b.width && a.height === b.height;
  return (
    b.type === "tile" &&
    a.side === b.side &&
    a.neighbor === b.neighbor &&
    Math.abs(a.share - b.share) < 1e-6
  );
}
type PlacementHistory = {
  initial_workspace: number | null;
  initial_floating: boolean | null;
  workspace_source:
    | "unknown"
    | "active-workspace"
    | "app-history"
    | "invoking-dialog"
    | "rule"
    | "workspace-launch";
  workspace_rule: number | null;
  mode_source: "unknown" | "tiled" | "dialog" | "rule" | "remembered";
  mode_rule: number | null;
  workspace_change: "manual" | "workspace-removed" | "workspace-launch" | null;
  mode_change: "manual" | "placement-refused" | "dialog" | null;
  size_conflict?: { requested: FrameSize; observed: FrameSize };
};
type DesktopWindow = {
  id: string;
  process_id: string;
  process_birth: string;
  title: string;
  process: string;
  class: string;
  workspace: string;
  monitor_id: string;
  rect: { x: number; y: number; width: number; height: number };
  placement?: PlacementHistory | null;
  icon?: string;
  state: {
    focused: boolean;
    visible: boolean;
    floating: boolean;
    fullscreen: boolean;
    suspended: boolean;
    can_drop?: boolean;
    tile_minimum?: FrameSize;
    can_group?: boolean;
    tab?: { group: string; index: number; selected: boolean };
    pinned?: boolean;
    scratchpad?: boolean;
    scratchpad_shown?: boolean;
    scratchpad_name?: string;
    can_pin?: boolean;
    can_stash?: boolean;
    can_borrow?: boolean;
    borrowed_on?: string | null;
    home_rect?: DesktopWindow["rect"] | null;
    placement_candidate?: SavedPlacement;
    remembered_placement?: SavedPlacement;
  };
  rules: {
    index: number;
    commands: string[];
    matches: {
      index: number;
      matched: boolean;
      conditions: {
        field: string;
        operator: string;
        value: string;
        matched: boolean;
      }[];
    }[];
  }[];
};
type Desktop = {
  generation: string;
  revision: string;
  paused: boolean;
  session_suspended: boolean;
  undo: {
    available: boolean;
    label: string | null;
    reason: string | null;
    redo_label?: string | null;
  };
  active_workspace: string | null;
  total_windows: number;
  truncated: boolean;
  rule_evaluation: "current-metadata";
  workspaces: {
    name: string;
    monitor_id: string;
    active: boolean;
    windows: number;
    bounds: DesktopWindow["rect"];
  }[];
  windows: DesktopWindow[];
};
const dropZones = [
  ["center", "Swap with"],
  ["left", "Left of"],
  ["right", "Right of"],
  ["top", "Above"],
  ["bottom", "Below"],
] as const;
type DropZone = (typeof dropZones)[number][0];
type TileDrop = { type: "tile-drop"; target: DesktopWindow; zone: DropZone };
type WindowTool =
  | "borrow-here"
  | "return-borrowed"
  | "ungroup"
  | "remember-placement"
  | "forget-placement"
  | "pin"
  | "unpin"
  | "scratchpad-stash"
  | "scratchpad-show"
  | "scratchpad-hide"
  | "scratchpad-release";
type WindowAction =
  | { type: "group-tabs"; target: DesktopWindow }
  | TileDrop
  | { type: "focus" | "float" | "tile" | WindowTool }
  | { type: "scratchpad-name"; name: string }
  | { type: "move-to-workspace"; workspace: string; follow: boolean };
const windowTarget = (window: DesktopWindow) => ({
  id: window.id,
  process_id: window.process_id,
  process_birth: window.process_birth,
});
let desktop: Desktop | null | undefined;
let startingMoon = false;
let launchError = window.moonStartError;
let desktopError: string | undefined;
let desktopLoading = false;
let desktopBusy = false;
let desktopFilter = "";
let desktopPanel: HTMLElement | undefined;
let previewFrame = 0;
let previewObserver: ResizeObserver | undefined;
let previewEpoch = 0;
let previewsRequested = false;
function canDrop(window: DesktopWindow): boolean {
  const { can_drop, floating, fullscreen, suspended, pinned, scratchpad } =
    window.state;
  return (
    !!can_drop &&
    !floating &&
    !fullscreen &&
    !suspended &&
    !pinned &&
    !scratchpad
  );
}
function hiddenScratchpad({ state }: DesktopWindow): boolean {
  return !!state.scratchpad && !state.scratchpad_shown;
}
function describeWindow({ state }: DesktopWindow): string {
  if (state.borrowed_on) return `Borrowed on ${state.borrowed_on}`;
  if (state.tab) return state.tab.selected ? "Selected tab" : "Tab";
  if (state.pinned) return "Pinned";
  if (state.scratchpad) {
    const label = state.scratchpad_name
      ? `Scratchpad · ${state.scratchpad_name}`
      : "Scratchpad";
    return state.scratchpad_shown ? `${label} · Shown` : `${label} · Hidden`;
  }
  return state.floating ? "Floating" : "Tiled";
}
type DropFrames = {
  rect: DesktopWindow["rect"];
  return_rect?: DesktopWindow["rect"];
};
function dropTile(
  snapshot: Desktop,
  source: DesktopWindow,
  action: TileDrop,
  preview: boolean,
) {
  return request<DropFrames>("tile-drop", {
    generation: snapshot.generation,
    revision: snapshot.revision,
    source: windowTarget(source),
    target: windowTarget(action.target),
    zone: action.zone,
    preview,
  });
}
function positionTile(
  slot: HTMLElement,
  rect: DesktopWindow["rect"],
  bounds: DesktopWindow["rect"],
): void {
  const width = Math.max(1, bounds.width);
  const height = Math.max(1, bounds.height);
  slot.style.left = `${Math.max(0, ((rect.x - bounds.x) / width) * 100)}%`;
  slot.style.top = `${Math.max(0, ((rect.y - bounds.y) / height) * 100)}%`;
  slot.style.width = `${Math.min(100, (rect.width / width) * 100)}%`;
  slot.style.height = `${Math.min(100, (rect.height / height) * 100)}%`;
}
// One native preview at a time. If the pointer crosses several zones before
// the host replies, only the latest request is still useful.
let nextPreview: (() => Promise<void>) | undefined;
let previewBusy = false;
async function flushTilePreviews(): Promise<void> {
  if (previewBusy) return;
  previewBusy = true;
  try {
    while (nextPreview) {
      const run = nextPreview;
      nextPreview = undefined;
      await run();
    }
  } finally {
    previewBusy = false;
  }
}
function swapCaption(
  item: DesktopWindow,
  other: DesktopWindow,
  snapshot: Desktop,
  compact = false,
): string {
  if (compact && item.process !== other.process) return item.process;
  const name = item.title || item.process;
  if (name !== (other.title || other.process)) return name;
  if (item.process !== other.process) return `${name} (${item.process})`;
  const index = snapshot.windows.indexOf(item) + 1;
  return `${index} · ${name}`;
}
function previewTile(
  snapshot: Desktop,
  source: DesktopWindow,
  action: TileDrop,
  canvas: HTMLElement,
  origin: HTMLElement | null,
  ready: (error?: string, frames?: DropFrames) => void,
): () => void {
  const swap = action.zone === "center";
  const incoming = el(
    "div",
    swap ? "tile-landing swap-incoming" : "tile-landing",
  );
  const back = swap ? el("div", "tile-return") : undefined;
  const covered: HTMLElement[] = [];
  for (const marker of [incoming, back]) {
    if (!marker) continue;
    marker.setAttribute("aria-hidden", "true");
    marker.hidden = true;
  }
  canvas.append(incoming);
  if (back) origin?.append(back);

  function replaceLabel(
    map: HTMLElement,
    former: DesktopWindow,
    next: DesktopWindow,
    marker: HTMLElement,
  ) {
    const button = Array.from(
      map.querySelectorAll<HTMLElement>(".window-preview"),
    ).find((item) => item.dataset.windowId === former.id);
    if (button) {
      button.classList.add("swap-covered");
      covered.push(button);
    }
    marker.append(
      appIcon(next),
      el("span", "preview-app", swapCaption(next, former, snapshot, true)),
    );
  }
  const bounds = (item: DesktopWindow) =>
    snapshot.workspaces.find((w) => w.name === item.workspace)!.bounds;
  nextPreview = async () => {
    if (!incoming.isConnected) return;
    try {
      const frames = await dropTile(snapshot, source, action, true);
      if (!incoming.isConnected) return;
      if (back) {
        if (!frames.return_rect || !origin || !back.isConnected) {
          ready(
            "Moon could not preview both tiles. Refresh Overview and try again.",
          );
          return;
        }
        positionTile(back, frames.return_rect, bounds(source));
        replaceLabel(canvas, action.target, source, incoming);
        replaceLabel(origin, source, action.target, back);
        back.hidden = false;
      }
      positionTile(incoming, frames.rect, bounds(action.target));
      incoming.hidden = false;
      ready(undefined, frames);
    } catch (error) {
      if (incoming.isConnected)
        ready(error instanceof Error ? error.message : String(error));
    }
  };
  void flushTilePreviews();
  return () => {
    incoming.remove();
    back?.remove();
    for (const button of covered) button.classList.remove("swap-covered");
  };
}
function tileAtPointer(
  drag: WindowDrag,
  slot?: HTMLElement | null,
): TileDrop | undefined {
  if (!slot || !canDrop(drag.window)) return;
  const target = drag.snapshot.windows.find(
    (item) => item.id === slot.dataset.windowId,
  );
  if (!target || target.id === drag.window.id || !canDrop(target)) return;
  const r = slot.getBoundingClientRect();
  const x = (drag.x - r.left) / r.width;
  const y = (drag.y - r.top) / r.height;
  if (!(x >= 0 && x < 1 && y >= 0 && y < 1)) return;
  const distances = [x, 1 - x, y, 1 - y];
  const nearest = Math.min(...distances);
  const zone =
    nearest < 0.25
      ? (["left", "right", "top", "bottom"] as const)[
          distances.indexOf(nearest)
        ]!
      : "center";
  return { type: "tile-drop", target, zone };
}
type WindowDrag = {
  snapshot: Desktop;
  window: DesktopWindow;
  handle: HTMLButtonElement;
  pointer: number;
  startX: number;
  startY: number;
  x: number;
  y: number;
  active: boolean;
  workspace?: string;
  ghost?: HTMLElement;
  drop?: TileDrop;
  clearLanding?: () => void;
  previewError?: string;
  swapReady?: boolean;
};
let dragWindow: WindowDrag | undefined;
let dragFrame = 0;
function finishWindowDrag(commit = false): void {
  const drag = dragWindow;
  if (!drag) return;
  dragWindow = undefined;
  cancelAnimationFrame(dragFrame);
  drag.ghost?.remove();
  drag.clearLanding?.();
  document
    .querySelectorAll(".drop-target")
    .forEach((card) => card.classList.remove("drop-target"));
  document.body.classList.remove("moving-window");
  if (drag.handle.hasPointerCapture(drag.pointer))
    drag.handle.releasePointerCapture(drag.pointer);
  if (drag.active) drag.handle.dataset.suppressClick = "true";
  if (commit && drag.active && drag.drop) {
    if (drag.previewError) {
      showError(drag.previewError);
      void refreshDesktop();
    } else if (drag.drop.zone === "center" && !drag.swapReady) {
      toast("Swap canceled. Wait for both tiles to appear before releasing.");
      schedulePreviews();
    } else void actOnWindow(drag.snapshot, drag.window, drag.drop);
  } else if (commit && drag.active && drag.workspace) {
    void actOnWindow(drag.snapshot, drag.window, {
      type: "move-to-workspace",
      workspace: drag.workspace,
      follow: false,
    });
  } else schedulePreviews();
}
function updateWindowDrag(): void {
  const drag = dragWindow;
  if (!drag?.active) return;
  const scroll = document.querySelector<HTMLElement>(".scroll")!;
  const view = scroll.getBoundingClientRect();
  // Scroll only while an active gesture is held at the canvas edge.
  const edge = 42;
  if (drag.x >= view.left && drag.x <= view.right) {
    if (drag.y < view.top + edge)
      scroll.scrollTop -= Math.min(14, (view.top + edge - drag.y) / 3);
    else if (drag.y > view.bottom - edge)
      scroll.scrollTop += Math.min(14, (drag.y - view.bottom + edge) / 3);
  }
  const under = document.elementFromPoint(drag.x, drag.y);
  const hit = under?.closest<HTMLElement>(".workspace-card");
  const slot = under?.closest<HTMLElement>(".window-preview");
  const drop =
    slot && desktopPanel?.contains(slot)
      ? tileAtPointer(drag, slot)
      : undefined;
  if (drop?.target !== drag.drop?.target || drop?.zone !== drag.drop?.zone) {
    drag.clearLanding?.();
    drag.drop = drop;
    drag.previewError = undefined;
    drag.swapReady = false;
    if (drop && slot) {
      drag.clearLanding = previewTile(
        drag.snapshot,
        drag.window,
        drop,
        slot.parentElement!,
        drag.handle
          .closest(".workspace-card")
          ?.querySelector<HTMLElement>(".workspace-canvas") ?? null,
        (error, frames) => {
          drag.previewError = error;
          drag.swapReady = !!frames?.return_rect;
        },
      );
    }
  }
  drag.workspace =
    !drop &&
    hit &&
    desktopPanel?.contains(hit) &&
    hit.dataset.workspace !== drag.window.workspace
      ? hit.dataset.workspace
      : undefined;
  document.querySelectorAll<HTMLElement>(".workspace-card").forEach((card) => {
    card.classList.toggle("drop-target", card === hit && !!drag.workspace);
  });
  drag.ghost!.textContent = drag.previewError
    ? "Cannot place here · Esc to cancel"
    : drop?.zone === "center" && !drag.swapReady
      ? "Checking swap…"
      : drop
        ? `${dropZones.find(([zone]) => zone === drop.zone)![1]} ${drop.zone === "center" ? swapCaption(drop.target, drag.window, drag.snapshot, true) : drop.target.process}`
        : drag.workspace
          ? `Move ${drag.window.process} to workspace ${drag.workspace}`
          : `Move ${drag.window.process} · Esc to cancel`;
  drag.ghost!.style.left = `${Math.min(Math.max(8, drag.x + 14), Math.max(8, innerWidth - drag.ghost!.offsetWidth - 8))}px`;
  drag.ghost!.style.top = `${Math.min(Math.max(8, drag.y + 18), Math.max(8, innerHeight - drag.ghost!.offsetHeight - 8))}px`;
  dragFrame = requestAnimationFrame(updateWindowDrag);
}
function windowDragHandle(
  snapshot: Desktop,
  source: DesktopWindow,
  disabled: boolean,
): HTMLButtonElement {
  const handle = el("button", "window-drag", "⠿");
  handle.disabled =
    disabled ||
    source.state.suspended ||
    !!source.state.borrowed_on ||
    source.state.tab?.selected === false;
  handle.setAttribute("aria-label", `Move ${source.title || source.process}`);
  bindWindowDrag(handle, snapshot, source);
  return handle;
}
function bindWindowDrag(
  handle: HTMLButtonElement,
  snapshot: Desktop,
  source: DesktopWindow,
): void {
  handle.type = "button";
  handle.title = canDrop(source)
    ? "Drag to a tile’s center to swap, or to an edge to split. Select for options."
    : "Drag to another workspace, or select to choose where to move";
  handle.addEventListener("dragstart", (event) => event.preventDefault());
  handle.addEventListener("click", (event) => {
    if (event.detail && handle.dataset.suppressClick) {
      delete handle.dataset.suppressClick;
      return;
    }
    windowDetails(source);
  });
  handle.addEventListener("pointerdown", (event) => {
    if (
      !event.isPrimary ||
      event.button !== 0 ||
      handle.disabled ||
      desktopBusy ||
      busy ||
      confirmationOpen
    )
      return;
    finishWindowDrag();
    delete handle.dataset.suppressClick;
    handle.focus();
    handle.setPointerCapture(event.pointerId);
    dragWindow = {
      snapshot,
      window: source,
      handle,
      pointer: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      x: event.clientX,
      y: event.clientY,
      active: false,
    };
    clearPreviews();
  });
  handle.addEventListener("lostpointercapture", (event) => {
    if (dragWindow?.pointer === event.pointerId && dragWindow.handle === handle)
      finishWindowDrag();
  });
}
document.addEventListener("pointermove", (event) => {
  const drag = dragWindow;
  if (!drag || event.pointerId !== drag.pointer) return;
  drag.x = event.clientX;
  drag.y = event.clientY;
  if (
    !drag.active &&
    Math.hypot(drag.x - drag.startX, drag.y - drag.startY) >= 6
  ) {
    drag.active = true;
    drag.ghost = el("div", "window-drag-ghost");
    drag.ghost.setAttribute("aria-hidden", "true");
    document.body.append(drag.ghost);
    document.body.classList.add("moving-window");
    updateWindowDrag();
  }
});
document.addEventListener("pointerup", (event) => {
  if (event.pointerId !== dragWindow?.pointer) return;
  dragWindow.x = event.clientX;
  dragWindow.y = event.clientY;
  // Resolve the target at release even if the next animation frame has not run.
  cancelAnimationFrame(dragFrame);
  updateWindowDrag();
  finishWindowDrag(true);
});
document.addEventListener("pointercancel", (event) => {
  if (event.pointerId === dragWindow?.pointer) finishWindowDrag();
});
document.addEventListener(
  "keydown",
  (event) => {
    if (event.key === "Escape" && dragWindow) {
      event.preventDefault();
      event.stopImmediatePropagation();
      finishWindowDrag();
    }
  },
  true,
);
window.addEventListener("blur", () => finishWindowDrag());
function clearPreviews(): void {
  previewEpoch++;
  cancelAnimationFrame(previewFrame);
  document
    .querySelectorAll(".native-preview-shown")
    .forEach((slot) => slot.classList.remove("native-preview-shown"));
  if (window.ipc && previewsRequested) {
    previewsRequested = false;
    void request("previews", { items: [] }).catch(() => {});
  }
}
function schedulePreviews(): void {
  cancelAnimationFrame(previewFrame);
  previewFrame = requestAnimationFrame(() => {
    void updatePreviews();
  });
}
async function updatePreviews(): Promise<void> {
  if (
    active !== "Overview" ||
    search ||
    confirmationOpen ||
    document.hidden ||
    dragWindow ||
    content.querySelector('.window-jump[aria-pressed="true"]') ||
    !desktop ||
    !desktopPanel?.isConnected
  ) {
    clearPreviews();
    return;
  }
  const snapshot = desktop;
  const epoch = ++previewEpoch;
  const viewport = document.querySelector(".scroll")!.getBoundingClientRect();
  const slots = Array.from(
    desktopPanel.querySelectorAll<HTMLElement>(".window-preview"),
  );
  const items = slots
    .flatMap((slot) => {
      const window = snapshot.windows.find(
        (item) => item.id === slot.dataset.windowId,
      );
      const rect = slot.getBoundingClientRect();
      const canvas = slot.closest(".workspace-canvas")!.getBoundingClientRect();
      if (
        !window ||
        slot.classList.contains("borrowed-home") ||
        rect.width < 16 ||
        rect.height < 16 ||
        rect.top < Math.max(0, viewport.top, canvas.top) ||
        rect.left < Math.max(0, viewport.left, canvas.left) ||
        rect.bottom > Math.min(innerHeight, viewport.bottom, canvas.bottom) ||
        rect.right > Math.min(innerWidth, viewport.right, canvas.right)
      )
        return [];
      return [
        {
          target: windowTarget(window),
          rect: {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
          },
        },
      ];
    })
    .slice(0, 32);
  try {
    previewsRequested = true;
    const result = await request<{ shown: string[]; unavailable: string[] }>(
      "previews",
      { generation: snapshot.generation, revision: snapshot.revision, items },
    );
    if (
      epoch !== previewEpoch ||
      desktop !== snapshot ||
      !desktopPanel.isConnected
    )
      return;
    for (const slot of slots)
      slot.classList.toggle(
        "native-preview-shown",
        result.shown.includes(slot.dataset.windowId!),
      );
  } catch {
    /* Geometry and app names remain available when native previews cannot be shown. */
  }
}
async function refreshDesktop(): Promise<void> {
  if (desktopLoading) return;
  const restoreJump = document.activeElement?.matches(
    ".desktop-search .window-jump",
  );
  desktopLoading = true;
  paintDesktop();
  try {
    desktop = await request<Desktop>("desktop");
    desktopError = undefined;
    launchError = undefined;
  } catch (error) {
    if (error instanceof HostError && error.code === "stopped") {
      desktop = null;
      desktopError = undefined;
    } else {
      if (desktop === null) desktop = undefined;
      desktopError = error instanceof Error ? error.message : String(error);
    }
  } finally {
    desktopLoading = false;
    paintDesktop();
    document
      .querySelector("dialog .tile-editor")
      ?.dispatchEvent(new Event("desktop-refreshed"));
    // A refresh cancels a partial label. Keep keyboard focus on the new
    // trigger unless the user has already moved to another control.
    if (restoreJump && document.activeElement === document.body)
      (
        document.querySelector<HTMLButtonElement>(
          ".desktop-search .window-jump:enabled, .desktop-panel .start-moon",
        ) ?? document.querySelector<HTMLInputElement>("#window-search")
      )?.focus();
  }
  if (!desktopError) await syncRuntime(!!desktop);
}
async function syncRuntime(running: boolean): Promise<void> {
  if (
    settingsAvailable &&
    (loaded.runtime.running !== running || loaded.runtime.unavailable)
  ) {
    try {
      loaded.runtime = await request<Loaded["runtime"]>("status");
      updateStatus();
      if (active === "General") paintOverview();
    } catch (error) {
      showError(error);
    }
  }
}

function startControls(): HTMLElement {
  const panel = el("div");
  if (launchError) panel.append(el("p", "notice error", launchError));
  const start = button(
    startingMoon ? "Starting Moon…" : "Start Moon",
    startMoon,
    "primary start-moon",
  );
  start.disabled = startingMoon;
  panel.append(start);
  return panel;
}
async function startMoon(): Promise<void> {
  if (startingMoon) return;
  startingMoon = true;
  launchError = undefined;
  const repaint = () => {
    if (active === "Overview") paintDesktop();
    else if (active === "General" && settingsAvailable) paintOverview();
  };
  repaint();
  try {
    await request("start-moon");
    if (settingsAvailable) await refreshStatus();
    if (active === "Overview") await refreshDesktop();
    else if (active === "General") await refreshOverview();
  } catch (error) {
    launchError = error instanceof Error ? error.message : String(error);
  } finally {
    startingMoon = false;
    repaint();
  }
}
function describeWindowAction(
  window: DesktopWindow,
  action: WindowAction,
): string {
  switch (action.type) {
    case "group-tabs":
      return `Grouped ${window.process} with ${action.target.process}.`;
    case "ungroup":
      return `Moved ${window.process} to a separate tile.`;
    case "tile-drop":
      return action.zone === "center"
        ? `Swapped ${window.process} and ${action.target.process}.`
        : `Split the tile with ${action.target.process}.`;
    case "move-to-workspace":
      return `Moved ${window.process} to workspace ${action.workspace}.`;
    case "focus":
      return `Opened ${window.title || window.process}.`;
    case "float":
      return `${window.process} is now floating.`;
    case "tile":
      return `${window.process} is now tiled.`;
    case "borrow-here":
      return `Borrowed ${window.process} from workspace ${window.workspace}.`;
    case "return-borrowed":
      return `Returned ${window.process} to workspace ${window.workspace}.`;
    case "remember-placement":
      return `Moon will remember this placement for ${window.process}.`;
    case "forget-placement":
      return `Forgot the placement for ${window.process}. Its workspace history is unchanged.`;
    case "pin":
      return `Pinned ${window.process} across workspaces on this monitor.`;
    case "unpin":
      return `Unpinned ${window.process} and kept it floating.`;
    case "scratchpad-stash":
      return `Sent ${window.process} to the scratchpad.`;
    case "scratchpad-show":
      return `Showing ${window.process} from the scratchpad.`;
    case "scratchpad-name":
      return action.name
        ? `Named this scratchpad window “${action.name}”.`
        : "Removed the scratchpad name.";
    case "scratchpad-hide":
      return `Hid ${window.process} in the scratchpad.`;
    case "scratchpad-release":
      return `Tiled ${window.process} on the active workspace.`;
  }
}
async function actOnWindow(
  snapshot: Desktop,
  window: DesktopWindow,
  action: WindowAction,
  returnToTab = false,
): Promise<void> {
  if (desktopBusy || busy || confirmationOpen) return;
  let dismissed = false;
  let succeeded = false;
  desktopBusy = true;
  clearPreviews();
  paintDesktop();
  try {
    if (action.type === "group-tabs")
      await request("group-tabs", {
        generation: snapshot.generation,
        revision: snapshot.revision,
        source: windowTarget(window),
        target: windowTarget(action.target),
      });
    else if (action.type === "tile-drop")
      await dropTile(snapshot, window, action, false);
    else
      await request("window-action", {
        generation: snapshot.generation,
        revision: snapshot.revision,
        target: windowTarget(window),
        action,
      });
    succeeded = true;
    if (
      !returnToTab &&
      (action.type === "focus" ||
        action.type === "scratchpad-show" ||
        action.type === "borrow-here") &&
      standaloneOverview &&
      !edits.length &&
      !invalidFields.size
    ) {
      await request("close");
      dismissed = true;
    }
    toast(describeWindowAction(window, action));
  } catch (error) {
    showError(error);
  } finally {
    desktopBusy = false;
    if (!dismissed) {
      await refreshDesktop();
      const tab = returnToTab || (succeeded && action.type === "group-tabs");
      if (tab || (succeeded && action.type !== "focus"))
        focusAfterRefresh(window, null, tab);
    }
  }
}
function sameWindow(a: DesktopWindow, b: DesktopWindow): boolean {
  return (
    a.id === b.id &&
    a.process_id === b.process_id &&
    a.process_birth === b.process_birth
  );
}
function focusAfterRefresh(
  target: DesktopWindow,
  previous?: HTMLElement | null,
  preferTab = false,
): void {
  if (desktop === null) {
    desktopPanel?.querySelector<HTMLButtonElement>(".start-moon")?.focus();
    return;
  }
  if (!desktop?.windows.some((item) => sameWindow(item, target))) {
    document.querySelector<HTMLInputElement>("#window-search")?.focus();
    return;
  }
  const row = Array.from(
    desktopPanel?.querySelectorAll<HTMLElement>(".desktop-window") ?? [],
  ).find((node) => node.dataset.windowId === target.id);
  const hidden = row?.closest("[hidden]");
  if (preferTab || hidden) {
    const tab = document.getElementById(`tile-tab-${target.id}`);
    if (tab?.matches(":enabled")) return tab.focus();
    const selected = row
      ?.closest(".tabbed-tile")
      ?.querySelector<HTMLButtonElement>(
        '[role="tab"][aria-selected="true"]:enabled',
      );
    if (selected) return selected.focus();
  }
  if (previous?.matches(".window-preview")) {
    const tile = Array.from(
      desktopPanel?.querySelectorAll<HTMLButtonElement>(
        "button.window-preview:enabled",
      ) ?? [],
    ).find((node) => node.dataset.windowId === target.id);
    if (tile) return tile.focus();
  }
  (
    (hidden
      ? null
      : row?.querySelector<HTMLButtonElement>(".window-options:enabled")) ??
    document.querySelector<HTMLInputElement>("#window-search")
  )?.focus();
}
async function changeLayoutHistory(direction: "undo" | "redo"): Promise<void> {
  if (
    !desktop ||
    !(direction === "undo"
      ? desktop.undo.available
      : desktop.undo.redo_label) ||
    desktopLoading ||
    desktopBusy ||
    busy ||
    desktop.paused ||
    desktop.session_suspended ||
    desktopError
  )
    return;
  const snapshot = desktop;
  let succeeded = false;
  desktopBusy = true;
  clearPreviews();
  paintDesktop();
  try {
    await request(`layout-${direction}`, {
      generation: snapshot.generation,
      revision: snapshot.revision,
    });
    succeeded = true;
    toast(
      direction === "undo"
        ? "Undid the last desktop layout change."
        : "Redid the desktop layout change.",
    );
  } catch (error) {
    showError(error);
  } finally {
    desktopBusy = false;
    await refreshDesktop();
    if (succeeded)
      (
        desktopPanel?.querySelector<HTMLButtonElement>(
          `.layout-${direction}:not(:disabled)`,
        ) ??
        desktopPanel?.querySelector<HTMLButtonElement>(
          ".layout-undo:not(:disabled), .layout-redo:not(:disabled)",
        ) ??
        document.querySelector<HTMLInputElement>("#window-search")
      )?.focus();
  }
}
function appIcon(window: DesktopWindow): HTMLElement {
  if (window.icon?.startsWith("data:image/bmp;base64,")) {
    const image = el("img", "app-icon");
    image.alt = "";
    image.src = window.icon;
    image.addEventListener(
      "error",
      () =>
        image.replaceWith(
          el(
            "span",
            "app-icon app-initial",
            window.process.slice(0, 1).toUpperCase(),
          ),
        ),
      { once: true },
    );
    return image;
  }
  const fallback = el(
    "span",
    "app-icon app-initial",
    window.process.slice(0, 1).toUpperCase() || "?",
  );
  fallback.setAttribute("aria-hidden", "true");
  return fallback;
}
function tabbedTile(
  snapshot: Desktop,
  tabs: DesktopWindow[],
  disabled: boolean,
  render: (
    item: DesktopWindow,
    row: HTMLElement,
    tab: HTMLButtonElement,
  ) => void,
): HTMLLIElement {
  const tile = el("li", "tabbed-tile");
  const list = el("div", "tile-tabs");
  list.setAttribute("role", "tablist");
  list.setAttribute("aria-label", "Windows sharing this tile");
  tile.append(list);
  for (const [index, item] of tabs.entries()) {
    const selected = !!item.state.tab?.selected;
    const caption = item.title || item.process;
    const label = `${caption} · ${item.process} · ${index + 1} of ${tabs.length}`;
    const tab = button(
      caption,
      () => actOnWindow(snapshot, item, { type: "focus" }, true),
      "quiet tile-tab",
    );
    tab.id = `tile-tab-${item.id}`;
    tab.setAttribute("aria-label", label);
    tab.title = label;
    tab.setAttribute("role", "tab");
    tab.setAttribute("aria-selected", String(selected));
    tab.tabIndex = selected ? 0 : -1;
    tab.disabled = disabled || item.state.suspended;
    tab.addEventListener("keydown", (event) => {
      const enabled = Array.from(
        list.querySelectorAll<HTMLButtonElement>("button:enabled"),
      );
      const current = enabled.indexOf(tab);
      let next: number;
      switch (event.key) {
        case "Home":
          next = 0;
          break;
        case "End":
          next = enabled.length - 1;
          break;
        case "ArrowLeft":
          next = (current + enabled.length - 1) % enabled.length;
          break;
        case "ArrowRight":
          next = (current + 1) % enabled.length;
          break;
        default:
          return;
      }
      event.preventDefault();
      enabled[next]?.focus();
    });
    const panel = el("div");
    panel.id = `tile-panel-${item.id}`;
    panel.setAttribute("role", "tabpanel");
    panel.setAttribute("aria-labelledby", tab.id);
    panel.hidden = !selected;
    tab.setAttribute("aria-controls", panel.id);
    list.append(tab);
    const row = el("div");
    render(item, row, tab);
    panel.append(row);
    tile.append(panel);
  }
  return tile;
}
function paintDesktop(): void {
  if (!desktopPanel?.isConnected) return;
  finishWindowDrag();
  clearPreviews();
  desktopPanel.replaceChildren();
  const searchToolbar = content.querySelector<HTMLElement>(".desktop-search");
  searchToolbar?.querySelector(".window-jump")?.remove();
  if (searchToolbar) searchToolbar.hidden = desktop === null;
  if (desktop === null) {
    desktopPanel.append(
      el("h2", "", "Moon is stopped"),
      el("p", "note", "Start Moon to arrange your windows and see them here."),
      startControls(),
    );
    const refresh = button(
      desktopLoading ? "Checking…" : "Check status",
      refreshDesktop,
      "quiet",
    );
    refresh.disabled = desktopLoading || startingMoon;
    desktopPanel.append(refresh);
    return;
  }
  if (desktopError)
    desktopPanel.append(
      el(
        "div",
        "notice error",
        `${desktopError} Refresh the overview before trying another desktop action.`,
      ),
    );
  const toolbar = el("div", "toolbar");
  toolbar.append(
    el(
      "p",
      "note",
      desktop
        ? `${desktop.total_windows} managed ${desktop.total_windows === 1 ? "window" : "windows"}`
        : "Find your windows across workspaces.",
    ),
  );
  const actions = el("div", "actions");
  const refresh = button(
    desktopLoading ? "Refreshing…" : "Refresh windows",
    refreshDesktop,
    "quiet",
  );
  refresh.disabled = desktopLoading || desktopBusy;
  const undo = button(
    "Undo layout",
    () => changeLayoutHistory("undo"),
    "layout-undo",
  );
  const redo = button(
    "Redo layout",
    () => changeLayoutHistory("redo"),
    "layout-redo",
  );
  const blocked =
    desktopBusy ||
    desktopLoading ||
    !!desktopError ||
    !!desktop?.paused ||
    !!desktop?.session_suspended;
  undo.disabled = blocked || !desktop?.undo.available;
  undo.title =
    desktop?.undo.label ?? desktop?.undo.reason ?? "No layout change to undo";
  redo.disabled = blocked || !desktop?.undo.redo_label;
  redo.title = desktop?.undo.redo_label ?? "No layout change to redo";
  actions.append(undo, redo, refresh);
  toolbar.append(actions);
  desktopPanel.append(toolbar);
  if (!desktop) {
    desktopPanel.append(
      el(
        "div",
        "empty",
        desktopLoading
          ? "Reading your desktop…"
          : "Your windows are unavailable.",
      ),
    );
    return;
  }
  const snapshot = desktop;
  if (snapshot.paused || snapshot.session_suspended)
    desktopPanel.append(
      el(
        "div",
        "notice",
        snapshot.session_suspended
          ? "Your Windows session is suspended. Desktop actions are unavailable."
          : "Moon is paused. Your workspace assignments are shown; tiling is not active.",
      ),
    );
  if (snapshot.truncated)
    desktopPanel.append(
      el(
        "p",
        "note",
        "This overview reached its display limit. Some windows or rule details are not shown.",
      ),
    );
  if (snapshot.undo.reason && !snapshot.undo.available)
    desktopPanel.append(el("p", "note", snapshot.undo.reason));
  const terms = desktopFilter.toLocaleLowerCase().trim().split(/\s+/);
  const matches = snapshot.windows.filter((window) =>
    terms.every((term) =>
      `${window.process} ${window.title} ${window.workspace} ${describeWindow(window)}`
        .toLocaleLowerCase()
        .includes(term),
    ),
  );
  if (desktopFilter.trim() && !matches.length)
    desktopPanel.append(
      el(
        "div",
        "empty",
        "No windows match. Try an app name, window title, or workspace.",
      ),
    );
  const jumpTargets: JumpTarget[] = [];
  const grid = el("div", "workspace-grid");
  const disabled =
    desktopBusy ||
    desktopLoading ||
    !!desktopError ||
    snapshot.paused ||
    snapshot.session_suspended;
  // Keep configured order within each group without changing the catalog or
  // the workspace choices used by keyboard-accessible Move controls.
  const workspaces = [
    ...snapshot.workspaces.filter((workspace) => workspace.active),
    ...snapshot.workspaces.filter(
      (workspace) => !workspace.active && workspace.windows > 0,
    ),
    ...snapshot.workspaces.filter(
      (workspace) => !workspace.active && workspace.windows === 0,
    ),
  ];
  for (const workspace of workspaces) {
    const members = matches.filter(
      (window) => window.workspace === workspace.name,
    );
    const guest = matches.find(
      (window) => window.state.borrowed_on === workspace.name,
    );
    if (desktopFilter.trim() && !members.length && !guest) continue;
    const card = el("section", "workspace-card");
    const empty = workspace.windows === 0 && !guest;
    card.classList.toggle("workspace-empty", empty);
    card.dataset.workspace = workspace.name;
    if (workspace.active) card.classList.add("workspace-active");
    const heading = el("div", "workspace-card-heading");
    heading.append(
      el("h2", "", `Workspace ${workspace.name}`),
      el(
        "span",
        "workspace-state",
        workspace.active
          ? "Active"
          : `${workspace.windows} ${workspace.windows === 1 ? "window" : "windows"}`,
      ),
    );
    card.append(heading);
    const slots = new Map<string, HTMLElement>();
    const groups = new Map<string, DesktopWindow[]>();
    for (const item of members) {
      const tab = item.state.tab;
      if (!tab || groups.has(tab.group)) continue;
      const tabs = snapshot.windows
        .filter(
          (candidate) =>
            candidate.workspace === workspace.name &&
            candidate.state.tab?.group === tab.group,
        )
        .sort((a, b) => a.state.tab!.index - b.state.tab!.index);
      if (tabs.length >= 2 && tabs.some((item) => item.state.tab?.selected))
        groups.set(tab.group, tabs);
    }
    const previews = members.filter(
      (item) => !hiddenScratchpad(item) && !item.state.tab,
    );
    for (const tabs of groups.values())
      previews.push(tabs.find((item) => item.state.tab?.selected)!);
    if (guest) previews.push(guest);
    if (previews.length) {
      const canvas = el("div", "workspace-canvas");
      canvas.setAttribute(
        "aria-label",
        `Layout of workspace ${workspace.name}`,
      );
      const bounds = workspace.bounds;
      canvas.style.aspectRatio = `${Math.max(1, bounds.width)} / ${Math.max(1, bounds.height)}`;
      for (const window of previews) {
        const slot =
          !disabled && canDrop(window)
            ? el("button", "window-preview")
            : el("div", "window-preview");
        slot.dataset.windowId = window.id;
        slots.set(window.id, slot);
        if (slot instanceof HTMLButtonElement) {
          slot.setAttribute(
            "aria-label",
            `Arrange ${window.title || window.process}`,
          );
          bindWindowDrag(slot, snapshot, window);
        } else slot.setAttribute("aria-hidden", "true");
        const away = !!window.state.borrowed_on && guest !== window;
        const rect = away ? window.state.home_rect : window.rect;
        if (!rect) continue;
        positionTile(slot, rect, bounds);
        slot.classList.toggle("borrowed-home", away);
        slot.classList.toggle("preview-focused", !away && window.state.focused);
        slot.append(
          appIcon(window),
          el("span", "preview-app", away ? "Borrowed" : window.process),
        );
        canvas.append(slot);
      }
      card.append(canvas);
    }
    if (guest) {
      const loan = el("div", "window-tool borrowed-window");
      const back = button(`Return to ${guest.workspace}`, () =>
        actOnWindow(snapshot, guest, { type: "return-borrowed" }),
      );
      const name = el(
        "span",
        "note",
        `Borrowed · ${guest.title || guest.process}`,
      );
      name.id = "borrowed-title";
      back.setAttribute("aria-describedby", name.id);
      back.disabled = disabled;
      loan.append(name, back);
      card.append(loan);
    }
    const showSizes = snapshot.windows.some(
      (item) => item.workspace === workspace.name && item.state.tile_minimum,
    );
    const list = el("ul", "workspace-windows");
    const windowRow = (
      window: DesktopWindow,
      row: HTMLElement,
      tab?: HTMLButtonElement,
    ) => {
      row.className = "desktop-window";
      row.dataset.windowId = window.id;
      const hidden = hiddenScratchpad(window);
      const activate = button(
        "",
        () =>
          actOnWindow(snapshot, window, {
            type: hidden ? "scratchpad-show" : "focus",
          }),
        "window-activate",
      );
      // A matching tab brings its whole group into view. Only the actual
      // matches are candidates for Enter and ArrowDown in search.
      if (members.includes(window)) activate.dataset.searchMatch = window.id;
      activate.disabled =
        disabled ||
        window.state.suspended ||
        (hidden && !window.state.can_stash);
      activate.setAttribute(
        "aria-label",
        hidden
          ? `Show ${window.title || window.process} from scratchpad`
          : `Activate ${window.title || window.process}`,
      );
      activate.append(appIcon(window));
      const copy = el("span", "window-copy");
      copy.append(
        el("strong", "", window.title || window.process),
        el(
          "span",
          "note",
          `${window.process}${showSizes && !window.state.floating && !window.state.suspended ? ` · ${frameSize(window.rect).replaceAll(" ", "\u00a0")}` : ""}${window.state.borrowed_on || window.state.floating || window.state.pinned || window.state.scratchpad ? " · " + describeWindow(window) : ""}${window.state.fullscreen ? " · Fullscreen" : ""}${window.state.suspended ? " · Unavailable" : ""}`,
        ),
      );
      activate.append(copy);
      if (!activate.disabled && !hidden && members.includes(window))
        jumpTargets.push({
          row: tab ?? activate,
          tile: slots.get(window.id),
          choose: () => activate.click(),
        });
      const details = button(
        "Options",
        () => windowDetails(window),
        "quiet window-options",
      );
      details.setAttribute(
        "aria-label",
        `Options for ${window.title || window.process}`,
      );
      details.disabled = desktopBusy || desktopLoading;
      row.append(
        windowDragHandle(snapshot, window, disabled || hidden),
        activate,
        details,
      );
    };
    const shown = new Set<string>();
    for (const window of members) {
      const tag = window.state.tab?.group;
      const tabs = tag ? groups.get(tag) : undefined;
      if (tag && tabs) {
        if (shown.has(tag)) continue;
        shown.add(tag);
        list.append(tabbedTile(snapshot, tabs, disabled, windowRow));
      } else {
        const row = el("li");
        windowRow(window, row);
        list.append(row);
      }
    }
    if (!members.length && !guest)
      list.append(el("li", "empty", "Drop a window here to move it."));
    card.append(list);
    grid.append(card);
  }
  const jumpHint = el("p", "note jump-hint");
  searchToolbar?.querySelector("#window-search")?.after(
    jumpButton(jumpTargets, jumpHint, (jumping) => {
      if (jumping) clearPreviews();
      else schedulePreviews();
    }),
  );
  desktopPanel.append(jumpHint, grid);
  schedulePreviews();
}
function renderDesktop(): void {
  const toolbar = el("div", "toolbar desktop-search");
  const search = el("input", "search");
  search.id = "window-search";
  search.type = "search";
  search.placeholder = "Find an app or window";
  search.setAttribute("aria-label", "Find an app or window");
  search.value = desktopFilter;
  search.addEventListener("input", () => {
    desktopFilter = search.value;
    paintDesktop();
  });
  search.addEventListener("keydown", (event) => {
    const match = desktopPanel?.querySelector<HTMLButtonElement>(
      ".window-activate[data-search-match]:enabled",
    );
    if (event.key === "Enter") {
      event.preventDefault();
      match?.click();
    }
    if (event.key === "Escape" && !search.value && standaloneOverview) {
      event.preventDefault();
      window.moonCloseRequested();
    }
    if (event.key === "Escape" && search.value) {
      event.preventDefault();
      search.value = "";
      desktopFilter = "";
      paintDesktop();
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      const tab =
        match &&
        document.getElementById(`tile-tab-${match.dataset.searchMatch}`);
      (tab ?? match)?.focus();
    }
  });
  const clear = button(
    "Clear search",
    () => {
      desktopFilter = "";
      search.value = "";
      paintDesktop();
      search.focus();
    },
    "quiet",
  );
  toolbar.append(search, clear);
  content.append(toolbar);
  desktopPanel = el("div", "desktop-panel");
  content.append(desktopPanel);
  paintDesktop();
  if (desktop === undefined && !desktopLoading && !desktopError)
    void refreshDesktop();
}
function editorDialog(
  title: string,
  build: (dialog: HTMLDialogElement, close: () => void) => void,
): void {
  if (confirmationOpen || busy) return;
  finishWindowDrag();
  clearPreviews();
  confirmationOpen = true;
  const previous = document.activeElement as HTMLElement | null;
  const rowId =
    previous?.closest<HTMLElement>("[data-window-id]")?.dataset.windowId;
  const origin = rowId && desktop?.windows.find((item) => item.id === rowId);
  const dialog = el("dialog", "editor-dialog");
  const heading = el("h2", "", title);
  heading.id = "editor-title";
  dialog.setAttribute("aria-labelledby", heading.id);
  const close = () => {
    if (libraryBusy) return;
    dialog.close();
    dialog.remove();
    confirmationOpen = false;
    if (previous?.isConnected) previous.focus();
    else if (origin) focusAfterRefresh(origin, previous);
    schedulePreviews();
  };
  dialog.append(heading);
  build(dialog, close);
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    close();
  });
  document.body.append(dialog);
  dialog.showModal();
  dialog.querySelector<HTMLElement>("input,select,button")?.focus();
}
function placementDetails(window: DesktopWindow): HTMLDetailsElement {
  const history = window.placement;
  const details = el("details");
  details.append(el("summary", "", "Why this window is here"));
  const list = el("dl", "placement-history");
  const add = (label: string, value: string) =>
    list.append(el("dt", "", label), el("dd", "", value));
  // Historical positions and rule numbers are one-based. The current catalog
  // can describe a different configuration, so never look them up by index.
  if (history?.initial_workspace) {
    const source = {
      "active-workspace": "The workspace was active on this monitor.",
      "app-history": "Moon remembered this app’s last workspace.",
      "workspace-launch":
        "Moon reserved a place for this app when you switched workspaces.",
      "invoking-dialog": "The dialog opened where you invoked it.",
      rule: history.workspace_rule
        ? `Rule ${history.workspace_rule} assigned this window.`
        : "An app rule assigned this window.",
      unknown: "The reason was not recorded.",
    };
    add(
      `Original workspace · position ${history.initial_workspace}`,
      source[history.workspace_source],
    );
  }
  if (history?.initial_floating != null) {
    const source = {
      tiled: "Moon used the default layout.",
      remembered: "Moon restored the placement you saved for this app.",
      dialog: "Moon recognized an application dialog.",
      rule: history.mode_rule
        ? `Rule ${history.mode_rule} set this behavior.`
        : "An app rule set this behavior.",
      unknown: "The reason was not recorded.",
    };
    add(
      `Original layout · ${history.initial_floating ? "Floating" : "Tiled"}`,
      source[history.mode_source],
    );
  }
  if (!list.childElementCount)
    add(
      "Original placement",
      "Moon has no record of how this window was first placed.",
    );
  else
    details.append(
      el(
        "p",
        "note",
        "Positions and rule numbers refer to the configuration Moon used when it first managed this window.",
      ),
    );
  if (history?.workspace_change) {
    const changes = {
      manual: "A move command changed the workspace.",
      "workspace-launch":
        "Moon brought this existing window here when you switched workspaces.",
      "workspace-removed":
        "Moon moved the window when its previous workspace was removed.",
    };
    add("Last workspace change", changes[history.workspace_change]);
  }
  const minimum = window.state.tile_minimum;
  if (minimum) {
    const axes = [
      minimum.width ? `${minimum.width} px wide` : "",
      minimum.height ? `${minimum.height} px tall` : "",
    ]
      .filter(Boolean)
      .join(" and ");
    add(
      "Minimum size",
      `This window needs at least ${axes}. Moon kept your split proportions for when it can fit again.`,
    );
  }
  if (history?.mode_change === "placement-refused" && history.size_conflict) {
    const { requested, observed } = history.size_conflict;
    add(
      "Size conflict",
      `The app used ${frameSize(observed)} for a ${frameSize(requested)} tile. Moon couldn’t fit the windows together, so it floated this one.`,
    );
  } else if (history?.mode_change) {
    const changes = {
      manual: `A command set the window to ${window.state.floating ? "float" : "tile"}.`,
      "placement-refused":
        "Moon switched to floating after the window repeatedly failed to fit its tile.",
      dialog: "Moon later recognized an application dialog.",
    };
    add("Last layout change", changes[history.mode_change]);
  }
  details.append(list);
  return details;
}
function tileEditor(
  snapshot: Desktop,
  source: DesktopWindow,
  close: () => void,
): HTMLDetailsElement | undefined {
  if (
    !canDrop(source) ||
    desktopBusy ||
    desktopLoading ||
    desktopError ||
    snapshot.paused ||
    snapshot.session_suspended
  )
    return;
  const targets = snapshot.windows.filter(
    (item) =>
      item !== source &&
      canDrop(item) &&
      snapshot.workspaces.some((w) => w.name === item.workspace),
  );
  if (!targets.length) return;
  const editor = el("details", "tile-editor");
  const fields = el("div", "fields");
  const maps = el("div", "drop-maps");
  maps.setAttribute("aria-hidden", "true");
  const status = el("p", "note");
  status.setAttribute("role", "status");
  let drop: TileDrop = {
    type: "tile-drop",
    target: targets[0]!,
    zone: "center",
  };
  const apply = button("Apply layout", () => {
    if (apply.disabled) return;
    close();
    return actOnWindow(snapshot, source, drop);
  });
  apply.disabled = true;
  const preview = () => {
    maps.replaceChildren();
    apply.disabled = true;
    if (!editor.open) return;
    const { target, zone } = drop;
    function workspaceMap(name: string) {
      const bounds = snapshot.workspaces.find((w) => w.name === name)!.bounds;
      const panel = el("div", "drop-map");
      panel.dataset.workspace = name;
      const canvas = el("div", "workspace-canvas");
      canvas.style.aspectRatio = `${Math.max(1, bounds.width)} / ${Math.max(1, bounds.height)}`;
      for (const item of snapshot.windows) {
        if (item.workspace !== name || !canDrop(item)) continue;
        const slot = el("div", "window-preview");
        slot.dataset.windowId = item.id;
        positionTile(slot, item.rect, bounds);
        slot.append(appIcon(item), el("span", "preview-app", item.process));
        canvas.append(slot);
      }
      panel.append(el("strong", "", `Workspace ${name}`), canvas);
      maps.append(panel);
      return canvas;
    }
    const destination = workspaceMap(target.workspace);
    const origin =
      zone === "center" && source.workspace !== target.workspace
        ? workspaceMap(source.workspace)
        : destination;
    status.textContent = "Checking layout…";
    previewTile(
      snapshot,
      source,
      drop,
      destination,
      origin,
      (error, frames) => {
        apply.disabled = !!error;
        if (error) {
          status.textContent = error;
        } else if (frames?.return_rect) {
          const size = (r: DesktopWindow["rect"]) => `${r.width} × ${r.height}`;
          const first = swapCaption(source, target, snapshot);
          const second = swapCaption(target, source, snapshot);
          const { rect, return_rect: back } = frames;
          if (source.workspace === target.workspace) {
            const [to, from] =
              rect.x + rect.width <= back.x
                ? ["left", "right"]
                : back.x + back.width <= rect.x
                  ? ["right", "left"]
                  : rect.y < back.y
                    ? ["upper", "lower"]
                    : ["lower", "upper"];
            status.textContent = `On workspace ${target.workspace}, ${first} takes the ${to} tile (${size(rect)}, filled). ${second} takes the ${from} tile (${size(back)}, outlined).`;
          } else {
            status.textContent = `${first} moves to the filled tile on workspace ${target.workspace} (${size(rect)}). ${second} moves to the outlined tile on workspace ${source.workspace} (${size(back)}).`;
          }
        } else {
          status.textContent = `Place ${source.title || source.process} ${dropZones.find(([id]) => id === zone)![1].toLowerCase()} ${target.title || target.process} on workspace ${target.workspace}.`;
        }
      },
    );
  };
  const destination = selectControl(
    "Destination tile",
    drop.target.id,
    targets.map((item) => [
      item.id,
      `${item.workspace} · ${swapCaption(item, source, snapshot)}`,
    ]),
    (id) => {
      drop = { ...drop, target: targets.find((item) => item.id === id)! };
      preview();
    },
  );
  fields.append(
    selectControl("Placement", drop.zone, dropZones, (zone) => {
      drop = { ...drop, zone: zone as DropZone };
      preview();
    }),
    destination,
  );
  const destinations = el("div", "jump-destinations");
  destinations.hidden = true;
  const picker = destination.querySelector("select")!;
  const jumpHint = el("p", "note jump-hint");
  const choices: JumpTarget[] = [];
  for (const { name, bounds } of snapshot.workspaces) {
    const members = targets.filter((item) => item.workspace === name);
    if (!members.length) continue;
    const map = el("div", "workspace-canvas");
    map.setAttribute("aria-hidden", "true");
    map.style.aspectRatio = `${Math.max(1, bounds.width)} / ${Math.max(1, bounds.height)}`;
    const list = el("ul");
    for (const item of members) {
      const tile = el("div", "window-preview");
      positionTile(tile, item.rect, bounds);
      map.append(tile);
      const row = el("li", "", swapCaption(item, source, snapshot));
      list.append(row);
      choices.push({
        tile,
        row,
        choose: () => {
          picker.value = item.id;
          picker.dispatchEvent(new Event("change"));
          picker.focus();
        },
      });
    }
    destinations.append(el("h3", "", "Workspace " + name), map, list);
  }
  const jump = jumpButton(choices, jumpHint, (active) => {
    destinations.hidden = !active;
    maps.hidden = active;
  });
  jump.setAttribute("aria-label", "Jump to destination");
  editor.append(
    el("summary", "", "Swap or split tiles"),
    fields,
    jump,
    jumpHint,
    destinations,
    maps,
    status,
    apply,
  );
  editor.addEventListener("desktop-refreshed", () => {
    if (
      !editor.open ||
      (!desktopError &&
        desktop?.generation === snapshot.generation &&
        desktop.revision === snapshot.revision &&
        desktop.windows.some((item) => sameWindow(item, source)) &&
        desktop.windows.some((item) => sameWindow(item, drop.target)) &&
        !desktop.session_suspended &&
        !desktop.paused)
    )
      return;
    close();
    toast("The desktop changed. Choose a destination again.");
  });
  editor.addEventListener("toggle", preview);
  return editor;
}
function scratchpadEditor(
  snapshot: Desktop,
  window: DesktopWindow,
  close: () => void,
  disabled: boolean,
): HTMLElement {
  const original = window.state.scratchpad_name ?? "";
  const group = el("div", "fields scratchpad-editor");
  const hint = el("div", "note");
  hint.id = "scratchpad-hint";
  hint.setAttribute("aria-live", "polite");
  const label = simple("Scratchpad name", original, validate, {
    placeholder: "Terminal",
  });
  const input = label.querySelector("input")!;
  input.disabled = disabled;
  input.autocomplete = "off";
  input.setAttribute("aria-describedby", hint.id);
  const save = button("Save name", () => {
    if (save.disabled) return;
    close();
    return actOnWindow(snapshot, window, {
      type: "scratchpad-name",
      name: input.value.trim(),
    });
  });
  function validate(): void {
    const name = input.value.trim();
    const duplicate =
      name &&
      snapshot.windows.some(
        (other) =>
          other.id !== window.id &&
          other.state.scratchpad_name?.toLowerCase() === name.toLowerCase(),
      );
    const error = duplicate
      ? "Another scratchpad window already uses this name."
      : name
        ? scratchpadNameError(name)
        : "";
    input.setCustomValidity(error);
    input.setAttribute("aria-invalid", String(!!error));
    save.textContent = !name && original ? "Clear name" : "Save name";
    save.disabled = disabled || !!error || name === original;
    hint.classList.toggle("danger", !!error);
    hint.textContent =
      error ||
      (name
        ? `In Shortcuts, bind “scratchpad toggle ${name}”. The name lasts until you release the window, close it or restart Moon.`
        : "Give this window a unique name for this session to use it in Shortcuts.");
  }
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && !event.isComposing) {
      event.preventDefault();
      save.click();
    }
  });
  group.append(label, save, hint);
  validate();
  return group;
}
type WindowOption = {
  control: HTMLElement;
  alias?: string;
  configure?: () => void;
  description?: string;
  unavailable?: string;
};

function windowActionSearch(
  dialog: HTMLDialogElement,
  close: () => void,
  snapshot: Desktop,
  target: DesktopWindow,
  options: WindowOption[],
  panel: HTMLElement,
  createRule: HTMLButtonElement,
): HTMLElement {
  const search = el("div", "action-search");
  const finder = el("div", "finder");
  const input = el("input", "search");
  input.type = "search";
  input.placeholder = "Find an action";
  input.autocomplete = "off";
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-label", input.placeholder);
  input.setAttribute("aria-autocomplete", "list");
  const results = el("div", "action-results");
  results.id = "window-actions";
  results.setAttribute("role", "listbox");
  results.setAttribute("aria-label", "Window actions");
  input.setAttribute("aria-controls", results.id);
  const message = el("div", "note");
  message.id = "action-status";
  message.setAttribute("role", "status");
  input.setAttribute("aria-describedby", message.id);
  const refresh = button("Refresh windows", async () => {
    close();
    await refreshDesktop();
    focusAfterRefresh(target);
  });
  refresh.hidden = true;
  finder.append(icon("search"), input);
  search.append(finder, message, results, refresh);

  let matches: WindowOption[] = [];
  let selected = -1;
  let checking = false;
  let version = 0;
  const select = (index: number) => {
    selected = index;
    for (const [i, option] of Array.from(results.children).entries())
      option.setAttribute("aria-selected", String(index === i));
    const active = results.children.item(index);
    if (active) {
      input.setAttribute("aria-activedescendant", active.id);
      active.scrollIntoView({ block: "nearest" });
    } else input.removeAttribute("aria-activedescendant");
  };
  const disabled = ({ control, unavailable }: WindowOption) =>
    control instanceof HTMLButtonElement ? control.disabled : !!unavailable;
  // Escape, editing the query and closing Options all invalidate a late reply.
  // The daemon also checks the original snapshot again at commit.
  const choose = async (option: WindowOption) => {
    if (checking || disabled(option) || !refresh.hidden || !dialog.open) return;
    checking = true;
    const check = version;
    message.textContent = "Checking this window…";
    let latest: Desktop | undefined;
    try {
      latest = await request<Desktop>("desktop");
    } catch {
      // Leave the original target in place until the user explicitly refreshes.
    }
    if (!dialog.open || check !== version) return;
    checking = false;
    if (
      !latest ||
      latest.generation !== snapshot.generation ||
      latest.revision !== snapshot.revision ||
      latest.paused !== snapshot.paused ||
      latest.session_suspended !== snapshot.session_suspended ||
      latest.windows.find((w) => w.state.focused)?.id !==
        snapshot.windows.find((w) => w.state.focused)?.id ||
      !latest.windows.some((item) => sameWindow(item, target)) ||
      desktopBusy ||
      desktopLoading ||
      desktopError
    ) {
      matches = [];
      select(-1);
      results.replaceChildren();
      results.hidden = true;
      input.setAttribute("aria-expanded", "false");
      input.readOnly = true;
      refresh.hidden = false;
      message.textContent = latest
        ? "The desktop changed. Refresh windows and choose the window again."
        : "Moon couldn’t check this window. Refresh windows to try again.";
      refresh.focus();
      return;
    }
    if (disabled(option)) return;
    clear();
    if (option.configure) option.configure();
    else option.control.click();
  };
  const render = () => {
    ++version;
    checking = false;
    const query = input.value.trim().toLocaleLowerCase();
    const terms = query.split(/\s+/);
    matches = query
      ? options.filter(({ control, alias }) => {
          const name = [control.textContent, alias]
            .join(" ")
            .toLocaleLowerCase();
          return terms.every((term) => name.includes(term));
        })
      : [];
    panel.hidden = createRule.hidden = !!query;
    results.replaceChildren();
    select(-1);
    results.hidden = !matches.length;
    input.setAttribute("aria-expanded", String(!results.hidden));
    message.hidden = !query;
    if (!query) message.textContent = "";
    else if (!matches.length)
      message.textContent =
        "No actions match. Try another name or press Escape to see all actions.";
    else if (matches.every(disabled))
      message.textContent =
        matches.length === 1
          ? "This action is unavailable."
          : "These actions are unavailable.";
    else if (matches.length === 1)
      message.textContent = "Press Enter to choose this action.";
    else
      message.textContent = `${matches.length} actions. Use the arrow keys to choose one, then press Enter.`;
    for (const [index, option] of matches.entries()) {
      const row = el("div", "action-option");
      const name = option.control.textContent!;
      row.id = `action-option-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      row.setAttribute("aria-label", name);
      row.append(el("span", "", name));
      let detail = option.description;
      if (disabled(option)) {
        row.setAttribute("aria-disabled", "true");
        detail =
          option.unavailable ?? "This window can’t use this action right now.";
      }
      if (detail) {
        const hint = el("span", "note", detail);
        hint.id = row.id + "-hint";
        row.setAttribute("aria-describedby", hint.id);
        row.append(hint);
      }
      row.addEventListener("mousedown", (event) => event.preventDefault());
      row.addEventListener("click", () => void choose(option));
      results.append(row);
    }
    if (matches.length === 1) select(0);
  };
  const clear = () => {
    input.value = "";
    render();
    input.focus();
  };
  input.addEventListener("input", render);
  dialog.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Escape" && input.value && refresh.hidden) {
      event.preventDefault();
      event.stopPropagation();
      clear();
      return;
    }
    if (
      event.target !== input ||
      !matches.length ||
      event.ctrlKey ||
      event.altKey ||
      event.metaKey ||
      event.shiftKey
    )
      return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (checking) return;
      const last = matches.length - 1;
      select(
        event.key === "ArrowDown"
          ? selected === last
            ? 0
            : selected + 1
          : selected <= 0
            ? last
            : selected - 1,
      );
    } else if (event.key === "Enter") {
      event.preventDefault();
      const option = matches[selected];
      if (option && !event.repeat) void choose(option);
    }
  });
  render();
  return search;
}
function windowDetails(window: DesktopWindow): void {
  const snapshot = desktop;
  if (!snapshot) return;
  editorDialog(window.title || window.process, (dialog, close) => {
    dialog.append(
      el(
        "p",
        "note",
        `${window.process} · Workspace ${window.workspace} · ${describeWindow(window)}${window.state.suspended ? "" : ` · ${frameSize(window.rect)}`}`,
      ),
    );
    dialog.classList.add("window-options-dialog");
    const heading = dialog.querySelector("h2")!;
    heading.title = heading.textContent!;
    const panel = el("div");
    const options: WindowOption[] = [];
    const unavailable = snapshot.paused
      ? "Moon is paused. Resume Moon to change windows."
      : snapshot.session_suspended
        ? "Unlock your Windows session to change windows."
        : window.state.suspended
          ? "Restore this window before changing it."
          : desktopLoading || desktopError
            ? "Refresh the overview before changing windows."
            : undefined;
    const choices = el("select");
    choices.setAttribute("aria-label", `Move ${window.process} to workspace`);
    for (const workspace of snapshot.workspaces) {
      const option = el("option", "", `Workspace ${workspace.name}`);
      option.value = workspace.name;
      choices.append(option);
    }
    choices.value = window.workspace;
    const move = button("Move window", () => {
      const name = choices.value;
      close();
      return actOnWindow(snapshot, window, {
        type: "move-to-workspace",
        workspace: name,
        follow: false,
      });
    });
    const toggle = button(
      window.state.floating ? "Tile window" : "Float window",
      () => {
        close();
        return actOnWindow(snapshot, window, {
          type: window.state.floating ? "tile" : "float",
        });
      },
    );
    choices.disabled = move.disabled = toggle.disabled = !!unavailable;
    const controls = el("div", "actions");
    controls.append(choices, move);
    if (!window.state.scratchpad) controls.append(toggle);
    if (
      !hiddenScratchpad(window) &&
      !window.state.borrowed_on &&
      window.state.tab?.selected !== false
    ) {
      panel.append(controls);
      options.push({
        control: move,
        configure: () => choices.focus(),
        description: "Choose a workspace, then confirm the move.",
        unavailable,
      });
      if (!window.state.scratchpad)
        options.push({ control: toggle, unavailable });
    }
    if (window.state.tab?.selected)
      panel.append(
        el(
          "p",
          "note",
          "Moving this tile moves all its tabs. Floating this window removes it from the group.",
        ),
      );
    const { pinned, scratchpad, scratchpad_shown, can_pin, can_stash } =
      window.state;
    if (pinned || scratchpad_shown)
      panel.append(
        el(
          "p",
          "note",
          pinned
            ? "Moving or tiling this window also unpins it."
            : "Moving this window removes it from the scratchpad.",
        ),
      );
    const tools = el("div", "window-tools");
    const addTool = (
      label: string,
      detail: string,
      type: WindowTool,
      available: boolean,
    ) => {
      const group = el("div", "window-tool");
      const run = button(label, () => {
        close();
        return actOnWindow(snapshot, window, { type });
      });
      run.disabled = move.disabled || !available;
      const hint = el(
        "span",
        "note",
        run.disabled && unavailable ? unavailable : detail,
      );
      hint.id = `description-${type}`;
      run.setAttribute("aria-describedby", hint.id);
      group.append(hint, run);
      tools.append(group);
      options.push({ control: run, description: detail, unavailable });
    };
    if (window.state.tab) {
      addTool(
        "Remove from group",
        "Give this window its own tile next to the group.",
        "ungroup",
        true,
      );
    } else if (window.state.can_group) {
      const targets = snapshot.windows.filter(
        (item) =>
          item.id !== window.id &&
          item.workspace === window.workspace &&
          item.state.can_group,
      );
      if (targets.length) {
        const group = el("details", "tile-group");
        let target = targets[0]!;
        const select = selectControl(
          "Window to group with",
          target.id,
          targets.map((item, index) => [
            item.id,
            `${item.title || item.process} · ${item.process} · ${index + 1}`,
          ]),
          (id) => {
            target = targets.find((item) => item.id === id)!;
          },
        );
        const run = button("Group windows", () => {
          close();
          return actOnWindow(snapshot, window, { type: "group-tabs", target });
        });
        run.disabled = move.disabled || desktopLoading;
        const actions = el("div", "actions");
        actions.append(select, run);
        const summary = el("summary", "", "Group with…");
        group.append(
          summary,
          el("p", "note", "Share one tile. Choose a tab to switch windows."),
          actions,
        );
        panel.append(group);
        options.push({
          control: run,
          alias: summary.textContent!,
          description: "Choose a window to share this tile.",
          configure: () => {
            group.open = true;
            select.querySelector("select")?.focus();
          },
          unavailable,
        });
      }
    }
    if (window.state.borrowed_on)
      addTool(
        `Return to ${window.workspace}`,
        `Restore the tile and give workspace ${window.state.borrowed_on} its space back.`,
        "return-borrowed",
        true,
      );
    else if (pinned)
      addTool(
        "Unpin window",
        "Leave this window floating on the monitor’s current workspace.",
        "unpin",
        !!can_pin,
      );
    else if (scratchpad) {
      const nameEditor = scratchpadEditor(
        snapshot,
        window,
        close,
        move.disabled || !can_stash,
      );
      panel.append(nameEditor);
      const nameField = nameEditor.querySelector("input")!;
      options.push({
        control: nameEditor.querySelector("label")!,
        description: "Set or clear the name used by a shortcut.",
        configure: () => nameField.focus(),
        unavailable:
          unavailable ??
          (!can_stash
            ? "Restore this scratchpad window before naming it."
            : undefined),
      });
      if (scratchpad_shown)
        addTool(
          "Hide window",
          "Keep this window in the scratchpad for later.",
          "scratchpad-hide",
          !!can_stash,
        );
      else
        addTool(
          "Show window",
          "Bring this window to your active workspace.",
          "scratchpad-show",
          !!can_stash,
        );
      addTool(
        "Return to tiling",
        "Remove this window from the scratchpad and tile it on the active workspace.",
        "scratchpad-release",
        !!can_stash,
      );
    } else {
      if (window.state.can_borrow && snapshot.active_workspace)
        addTool(
          "Borrow here",
          `Use this tile on workspace ${snapshot.active_workspace} until you leave. Its place on ${window.workspace} stays reserved.`,
          "borrow-here",
          true,
        );
      if (can_pin || unavailable)
        addTool(
          "Pin window",
          "Keep this window visible across workspaces on its monitor.",
          "pin",
          true,
        );
      if (can_stash || unavailable)
        addTool(
          "Send to scratchpad",
          "Hide this window until you summon it from Overview or a shortcut.",
          "scratchpad-stash",
          true,
        );
    }
    const { placement_candidate: candidate, remembered_placement: saved } =
      window.state;
    if (candidate && (!saved || !samePlacement(saved, candidate))) {
      addTool(
        saved ? "Update placement" : "Remember this placement",
        placementDescription(candidate, window.process, snapshot),
        "remember-placement",
        true,
      );
    }
    if (
      saved &&
      !hiddenScratchpad(window) &&
      window.state.tab?.selected !== false
    ) {
      addTool(
        "Forget placement",
        `${placementDescription(saved, window.process, snapshot)} Workspace history stays the same.`,
        "forget-placement",
        true,
      );
    }
    if (tools.childElementCount) panel.append(tools);
    const editor = tileEditor(snapshot, window, close);
    if (editor) {
      panel.append(editor);
      options.push({
        control: editor.querySelector("summary")!,
        description: "Choose a placement and preview the layout.",
        configure: () => {
          editor.open = true;
          editor.querySelector("select")?.focus();
        },
      });
    }
    panel.append(placementDetails(window));
    const rules = el("details");
    rules.append(
      el("summary", "", "Rules matching this window now"),
      el(
        "p",
        "note",
        "Matches use current app and title information. They explain current matches, not the history of this window’s placement.",
      ),
    );
    if (!window.rules.length)
      rules.append(
        el(
          "p",
          "note",
          "No app rule currently matches. New windows normally join their monitor’s active workspace.",
        ),
      );
    for (const rule of window.rules) {
      rules.append(
        el("p", "", `Rule ${rule.index + 1}: ${rule.commands.join("; ")}`),
      );
      for (const match of rule.matches)
        rules.append(
          el(
            "p",
            "note",
            `${match.matched ? "Matches" : "Does not match"}: ${match.conditions.map((condition) => `${condition.field} ${condition.operator} “${condition.value}” (${condition.matched ? "yes" : "no"})`).join(" and ")}`,
          ),
        );
    }
    panel.append(rules);
    const actions = el("div", "actions");
    const createRule = button(
      "Create app rule",
      () => {
        close();
        createWindowRule(window);
      },
      "primary",
    );
    createRule.disabled = !settingsAvailable;
    if (!settingsAvailable)
      panel.append(
        el(
          "p",
          "note",
          "Fix the saved settings before creating a rule. Live window controls remain available.",
        ),
      );
    options.push({
      control: createRule,
      description: "Set how new windows from this app open.",
      unavailable: "Fix the saved settings before creating a rule.",
    });
    const search = windowActionSearch(
      dialog,
      close,
      snapshot,
      window,
      options,
      panel,
      createRule,
    );
    actions.append(button("Close", close), createRule);
    dialog.append(search, panel, actions);
  });
}
const asciiFold = (text: string) =>
  text.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
// Overview creates one exact process match and one behavior. A hand-written
// rule can use an unquoted workspace name or omit an empty command list.
function matchesOverviewRule(
  entry: Json,
  process: string,
  action: string,
  workspace: string,
): boolean {
  const rule = object(entry);
  const matches = array(rule.matches);
  const condition = object(matches[0]);
  const app = object(condition.process);
  if (
    matches.length !== 1 ||
    Object.keys(condition).length !== 1 ||
    Object.keys(app).length !== 1 ||
    typeof app.equals !== "string" ||
    asciiFold(app.equals.replace(/\.exe$/i, "")) !==
      asciiFold(process.replace(/\.exe$/i, ""))
  )
    return false;
  const behavior = commonRuleAction(array(rule.commands));
  if (action === "game")
    return rule["game-mode"] === "always" && behavior.action === "default";
  if (rule["game-mode"] !== undefined) return false;
  return (
    behavior.action === (action === "float" ? "set-floating" : action) &&
    (action !== "workspace" || behavior.workspace === workspace)
  );
}
function createWindowRule(selected: DesktopWindow): void {
  if (!desktop || !settingsAvailable) return;
  const windows = desktop.windows;
  editorDialog("Always place this app", (dialog, close) => {
    dialog.append(
      el(
        "p",
        "note",
        "Create a personal rule in your draft. Review it, then save when you’re ready.",
      ),
    );
    const app = el("select");
    app.setAttribute("aria-label", "App for the rule");
    for (const process of [
      ...new Set(windows.map((window) => window.process)),
    ].sort()) {
      const option = el("option", "", process);
      option.value = process;
      app.append(option);
    }
    app.value = selected.process;
    const action = el("select");
    action.setAttribute("aria-label", "Rule behavior");
    for (const [value, title] of [
      ["workspace", "Place in a workspace"],
      ["float", "Keep floating"],
      ["pin", "Pin across workspaces"],
      ["ignore", "Leave unmanaged"],
      ["game", "Use game mode"],
    ]) {
      const option = el("option", "", title);
      option.value = value!;
      action.append(option);
    }
    const workspace = el("select");
    workspace.setAttribute("aria-label", "Rule workspace");
    for (const value of array(draft.workspaces)) {
      const name = String(object(value).name);
      const option = el("option", "", name);
      option.value = name;
      workspace.append(option);
    }
    workspace.value = selected.workspace;
    // The live catalog can still use a workspace renamed in this draft.
    if (workspace.selectedIndex < 0) {
      const placeholder = el(
        "option",
        "",
        "Choose a workspace from your draft",
      );
      placeholder.value = "";
      placeholder.disabled = true;
      workspace.prepend(placeholder);
      workspace.value = "";
    }
    const preview = el("div", "notice");
    preview.setAttribute("role", "status");
    const update = () => {
      workspace.hidden = action.value !== "workspace";
      add.disabled = !workspace.hidden && !workspace.value;
      const matched = windows.filter(
        (window) => asciiFold(window.process) === asciiFold(app.value),
      );
      preview.replaceChildren(
        el(
          "strong",
          "",
          `${matched.length} managed ${matched.length === 1 ? "window currently matches" : "windows currently match"}`,
        ),
        el(
          "p",
          "note",
          matched
            .map(
              (window) =>
                `${window.title || window.process} — workspace ${window.workspace}`,
            )
            .join("; "),
        ),
      );
    };
    app.addEventListener("change", update);
    action.addEventListener("change", update);
    workspace.addEventListener("change", update);
    dialog.append(app, action, workspace, preview);
    const actions = el("div", "actions");
    const add = button(
      "Add rule to draft",
      () => {
        const command =
          action.value === "workspace"
            ? `move-to-workspace ${JSON.stringify(workspace.value)}`
            : action.value === "float"
              ? "set-floating"
              : action.value;
        const rule = {
          ...(action.value === "game"
            ? { "game-mode": "always", commands: [] }
            : { commands: [command] }),
          matches: [{ process: { equals: app.value } }],
        };
        const rules = personalRules();
        const duplicate = rules.findIndex((existing) =>
          matchesOverviewRule(
            existing,
            app.value,
            action.value,
            workspace.value,
          ),
        );
        if (duplicate >= 0) {
          toast(
            object(rules[duplicate]).enabled === false
              ? `Rule ${duplicate + 1} is disabled. Turn it on in App rules.`
              : "This personal rule is already in your draft.",
          );
          close();
          return;
        }
        stage(["rules"], [...rules, rule]);
        close();
        switchPage("Rules");
        toast("Added the app rule to your draft. Save changes to use it.");
      },
      "primary",
    );
    update();
    actions.append(button("Cancel", close), add);
    dialog.append(actions);
  });
}

type LibraryKind = "profile" | "theme";
type LibraryEntry = {
  kind: LibraryKind;
  name: string;
  builtin: boolean;
  values: Obj;
};
type LibraryCatalog = { source: string | null; entries: LibraryEntry[] };
let library: LibraryCatalog | undefined;
let libraryLoading = false;
let libraryError: string | undefined;
let libraryBusy = false;
const libraryPanels: Partial<Record<LibraryKind, HTMLElement>> = {};
async function refreshLibrary(): Promise<void> {
  if (libraryLoading) return;
  libraryLoading = true;
  try {
    library = await request<LibraryCatalog>("library-list");
    libraryError = undefined;
  } catch (error) {
    libraryError = error instanceof Error ? error.message : String(error);
  } finally {
    libraryLoading = false;
    if (!confirmationOpen) {
      paintLibrary("theme");
      paintLibrary("profile");
    }
  }
}
function stageLibraryEdits(changes: Edit[]): void {
  for (const change of changes) {
    if (change.path[0] === "workspace-launch")
      throw new Error("Profiles cannot change the apps you open on switch.");
    if (change.path[0] === "workspaces") {
      const values =
        change.op === "set"
          ? change.value
          : loaded.snapshot.defaults.workspaces;
      const missing = orphanedLaunches(values);
      if (missing.length)
        throw new Error(
          `This setup has no workspace named “${missing[0].workspace}”. Remove its apps on switch or rename the workspace before applying this setup.`,
        );
    }
  }
  rememberDraft();
  for (const change of changes) {
    if (change.op === "set") applyDraft(change.path, change.value);
    else {
      edits = edits.filter(
        (existing) =>
          !change.path.every((part, index) => part === existing.path[index]),
      );
      edits.push(change);
      put(draft, change.path, get(loaded.snapshot.defaults, change.path));
      clearInvalidFields(change.path);
    }
  }
  renderPage();
  updateFooter();
}
async function applyLibrary(entry: LibraryEntry): Promise<void> {
  if (libraryBusy || busy || invalidFields.size) return;
  libraryBusy = true;
  busy = true;
  busyLabel = "Preparing your draft…";
  content.inert = true;
  updateFooter();
  try {
    const result = await request<{ edits: Edit[] }>("library-apply", {
      kind: entry.kind,
      name: entry.name,
      config: libraryDraft(),
    });
    stageLibraryEdits(result.edits);
    toast(
      `${entry.name} is in your draft. Save changes to apply it to your desktop.`,
    );
  } finally {
    libraryBusy = false;
    busy = false;
    content.inert = false;
    updateFooter();
    if (!confirmationOpen) renderPage();
  }
}
function libraryNameDialog(kind: LibraryKind, entry?: LibraryEntry): void {
  if (!library || libraryBusy || busy) return;
  const snapshot = library;
  editorDialog(
    entry
      ? `Rename ${entry.name}`
      : kind === "profile"
        ? "Save this setup"
        : "Save your theme",
    (dialog, close) => {
      dialog.append(
        el(
          "p",
          "note",
          entry
            ? "Rename this saved item without changing your desktop or draft."
            : kind === "profile"
              ? "Save workspace and monitor assignments, spacing, appearance and movement preferences from your current draft. Apps, commands, rules and private file paths are not included."
              : "Save the current draft’s colors, borders and bar style. Widgets, shortcuts and commands are not included.",
        ),
      );
      const label = el("label", "", "Name");
      const name = el("input", "search");
      name.setAttribute("aria-label", "Saved item name");
      name.maxLength = 128; // At most 64 Unicode characters, including surrogate pairs.
      name.value = entry?.name ?? "";
      name.placeholder =
        kind === "profile" ? "Desk, Laptop, Presentation…" : "My theme";
      label.append(name);
      dialog.append(label);
      const replaceLabel = el("label", "replace-label");
      const replace = el("input");
      replace.type = "checkbox";
      replaceLabel.append(
        replace,
        document.createTextNode(" Replace the saved item with this name"),
      );
      replaceLabel.hidden = true;
      dialog.append(replaceLabel);
      const note = el("p", "note");
      dialog.append(note);
      const save = button(
        entry ? "Rename" : "Save to library",
        async () => {
          const text = name.value.trim();
          if (!text || !name.checkValidity()) {
            name.reportValidity();
            return;
          }
          libraryBusy = true;
          save.disabled = true;
          try {
            library = await request<LibraryCatalog>(
              entry ? "library-rename" : "library-save",
              entry
                ? {
                    expected_source: snapshot.source,
                    kind,
                    name: entry.name,
                    new_name: text,
                  }
                : {
                    expected_source: snapshot.source,
                    kind,
                    name: text,
                    config: libraryDraft(),
                    replace: replace.checked,
                  },
            );
            libraryError = undefined;
            libraryBusy = false;
            close();
            renderPage();
            toast(
              entry
                ? "Renamed the saved item."
                : "Saved to your local library. Your desktop configuration is unchanged.",
            );
          } finally {
            libraryBusy = false;
            if (dialog.isConnected) save.disabled = false;
          }
        },
        "primary",
      );
      name.required = true;
      const update = () => {
        const text = name.value.trim();
        const invalidName =
          Array.from(text).length > 64 ||
          /[\x00-\x1f\x7f-\x9f/\\:]/u.test(text);
        name.setCustomValidity(
          invalidName
            ? "Use up to 64 characters without control characters, slashes or colons."
            : "",
        );
        const match = snapshot.entries.find(
          (item) =>
            item.kind === kind &&
            item.name.toLowerCase() === name.value.trim().toLowerCase(),
        );
        replaceLabel.hidden = !!entry || !match || match.builtin;
        note.textContent = invalidName
          ? name.validationMessage
          : match?.builtin
            ? "This preset ships with Moon. Choose another name."
            : !entry && match
              ? "Saving will replace this library item only after you confirm above."
              : "";
        save.disabled =
          !name.value.trim() ||
          invalidName ||
          !!match?.builtin ||
          (!entry && !!match && !replace.checked);
      };
      name.addEventListener("input", () => {
        replace.checked = false;
        update();
      });
      replace.addEventListener("change", update);
      update();
      const actions = el("div", "actions");
      actions.append(button("Cancel", close), save);
      dialog.append(actions);
    },
  );
}
async function deleteLibrary(entry: LibraryEntry): Promise<void> {
  if (
    !library ||
    entry.builtin ||
    libraryBusy ||
    !(await confirmAction(
      `Remove ${entry.name}?`,
      "This removes the saved library item. Your current draft and desktop settings stay unchanged.",
      "Remove saved item",
      true,
    ))
  )
    return;
  libraryBusy = true;
  try {
    library = await request<LibraryCatalog>("library-delete", {
      expected_source: library.source,
      kind: entry.kind,
      name: entry.name,
    });
    renderPage();
    toast("Removed the saved item from your library.");
  } finally {
    libraryBusy = false;
    if (!confirmationOpen) renderPage();
  }
}
function importLibrary(kind: LibraryKind, initialDocument = ""): void {
  if (!library || libraryBusy) return;
  const snapshot = library;
  editorDialog(`Import a ${kind}`, (dialog, close) => {
    dialog.append(
      el(
        "p",
        "note",
        "Paste exported Moon data. Only the declared theme or profile settings are accepted; executable commands and private paths are not imported.",
      ),
    );
    const input = el("textarea", "library-document");
    input.setAttribute("aria-label", "Moon import data");
    input.spellcheck = false;
    input.maxLength = 65536;
    input.value = initialDocument;
    const preview = el(
      "p",
      "note",
      "Paste a document to review its name and type.",
    );
    preview.setAttribute("role", "status");
    const replaceLabel = el("label", "replace-label");
    const replace = el("input");
    replace.type = "checkbox";
    replaceLabel.append(
      replace,
      document.createTextNode(" Replace the saved item with this name"),
    );
    replaceLabel.hidden = true;
    const apply = button(
      "Import to library",
      async () => {
        libraryBusy = true;
        apply.disabled = true;
        try {
          library = await request<LibraryCatalog>("library-import", {
            expected_source: snapshot.source,
            document: input.value,
            replace: replace.checked,
          });
          libraryError = undefined;
          libraryBusy = false;
          close();
          renderPage();
          toast(
            "Imported to your library. Choose Apply to add it to your draft.",
          );
        } finally {
          libraryBusy = false;
          if (dialog.isConnected) update();
        }
      },
      "primary",
    );
    const update = () => {
      try {
        if (new TextEncoder().encode(input.value).length > 65536)
          throw new Error("Import data must be no larger than 64 KiB.");
        const document = JSON.parse(input.value) as {
          version?: number;
          kind?: string;
          name?: string;
        };
        if (
          document.version !== 1 ||
          document.kind !== kind ||
          typeof document.name !== "string" ||
          !document.name.trim()
        )
          throw new Error(`Paste a version 1 Moon ${kind} document.`);
        const match = snapshot.entries.find(
          (entry) =>
            entry.kind === kind &&
            entry.name.toLowerCase() === document.name!.toLowerCase(),
        );
        replaceLabel.hidden = !match || match.builtin;
        if (match?.builtin)
          throw new Error("Built-in names cannot be replaced.");
        preview.textContent = `${document.name} · ${kind}${match ? " · already in your library" : " · new library item"}. Imported values are validated before anything is stored.`;
        apply.disabled = libraryBusy || (!!match && !replace.checked);
      } catch (error) {
        preview.textContent = input.value
          ? error instanceof Error
            ? error.message
            : String(error)
          : "Paste a document to review its name and type.";
        apply.disabled = true;
        replaceLabel.hidden = true;
      }
    };
    input.addEventListener("input", () => {
      replace.checked = false;
      update();
    });
    replace.addEventListener("change", update);
    update();
    dialog.append(input, preview, replaceLabel);
    const actions = el("div", "actions");
    actions.append(button("Cancel", close), apply);
    dialog.append(actions);
  });
}
async function importLibraryFile(kind: LibraryKind): Promise<void> {
  if (libraryBusy || !library) return;
  libraryBusy = true;
  paintLibrary(kind);
  let result: { document: string } | null;
  try {
    result = await request<{ document: string } | null>("library-import-file");
  } finally {
    libraryBusy = false;
    paintLibrary(kind);
  }
  if (result) importLibrary(kind, result.document);
}
async function exportLibraryFile(entry: LibraryEntry): Promise<void> {
  if (libraryBusy) return;
  libraryBusy = true;
  paintLibrary(entry.kind);
  try {
    const result = await request<{ document: string }>("library-export", {
      kind: entry.kind,
      name: entry.name,
    });
    const saved = await request<{ saved: boolean }>("library-export-file", {
      suggested_name: `${entry.name}.moon-${entry.kind}.json`,
      document: result.document,
    });
    if (saved.saved) toast(`Exported ${entry.name}.`);
  } finally {
    libraryBusy = false;
    paintLibrary(entry.kind);
  }
}
async function exportLibrary(entry: LibraryEntry): Promise<void> {
  const result = await request<{ document: string }>("library-export", {
    kind: entry.kind,
    name: entry.name,
  });
  editorDialog(`Share ${entry.name}`, (dialog, close) => {
    dialog.append(
      el(
        "p",
        "note",
        "This document contains only the saved theme or profile settings. It does not include app titles, commands or private file paths.",
      ),
    );
    const text = el("textarea", "library-document");
    text.readOnly = true;
    text.value = result.document;
    text.setAttribute("aria-label", "Exported Moon data");
    dialog.append(text);
    const actions = el("div", "actions");
    actions.append(
      button("Close", close),
      button(
        "Copy data",
        async () => {
          await request("clipboard-copy", { text: result.document });
          toast("Copied Moon data to the clipboard.");
        },
        "primary",
      ),
    );
    dialog.append(actions);
  });
}
function renderLibrary(kind: LibraryKind): void {
  const panel = el("div", "library-panel");
  content.append(
    el("h2", "", kind === "theme" ? "Theme gallery" : "Saved setups"),
    panel,
  );
  libraryPanels[kind] = panel;
  paintLibrary(kind);
}
function paintLibrary(kind: LibraryKind): void {
  const panel = libraryPanels[kind];
  if (!panel?.isConnected) return;
  panel.replaceChildren();
  panel.append(
    el(
      "p",
      "note",
      kind === "theme"
        ? "Try a coordinated palette, or keep your own. Applying a theme changes only your draft until you save."
        : "Apply a setup to your draft, then save to use it. Apps on switch stay on this PC and are excluded from profiles.",
    ),
  );
  const toolbar = el("div", "toolbar");
  const actions = el("div", "actions");
  const save = button(
    kind === "theme" ? "Save your theme" : "Save this setup",
    () => libraryNameDialog(kind),
  );
  save.disabled = !library || libraryBusy || busy || invalidFields.size > 0;
  const importButton = button(
    `Import ${kind}`,
    () => importLibraryFile(kind),
    "quiet",
  );
  importButton.disabled = !library || libraryBusy;
  const refresh = button("Refresh library", refreshLibrary, "quiet");
  refresh.disabled = libraryLoading || libraryBusy;
  const paste = button(
    `Paste ${kind} data`,
    () => importLibrary(kind),
    "quiet",
  );
  paste.disabled = !library || libraryBusy;
  actions.append(save, importButton, paste, refresh);
  toolbar.append(actions);
  panel.append(toolbar);
  if (libraryError) panel.append(el("div", "notice error", libraryError));
  if (invalidFields.size)
    panel.append(
      el(
        "p",
        "note",
        "Fix the invalid draft fields before saving or applying library items.",
      ),
    );
  const entries = library?.entries.filter((entry) => entry.kind === kind) ?? [];
  const grid = el("div", "library-grid");
  for (const entry of entries) {
    const card = el("article", "library-card");
    const appearance =
      kind === "profile" ? object(entry.values.appearance) : entry.values;
    const palette = object(appearance.palette);
    const swatches = el("div", "swatches");
    swatches.setAttribute("aria-hidden", "true");
    for (const name of ["base", "surface0", "text", "terracotta"]) {
      const swatch = el("i");
      const color = palette[name];
      if (typeof color === "string" && /^#[0-9a-f]{6}$/i.test(color))
        swatch.style.background = color;
      else swatch.style.background = "var(--accent)";
      swatches.append(swatch);
    }
    card.append(
      swatches,
      el("h3", "", entry.name),
      el(
        "p",
        "note",
        kind === "profile"
          ? `${array(entry.values.workspaces).length} workspaces · ${entry.builtin ? "included with Moon" : "saved locally"}`
          : entry.builtin
            ? "Built-in theme · light and dark palettes"
            : "Your saved theme",
      ),
    );
    const apply = button(
      `Apply ${entry.name}`,
      () => applyLibrary(entry),
      "primary",
    );
    apply.disabled = libraryBusy || busy || invalidFields.size > 0;
    const controls = el("div", "actions");
    const exportFile = button(
      "Export",
      () => exportLibraryFile(entry),
      "quiet",
    );
    const share = button("Copy data", () => exportLibrary(entry), "quiet");
    exportFile.disabled = share.disabled = libraryBusy;
    controls.append(apply, exportFile, share);
    if (!entry.builtin)
      controls.append(
        button("Rename", () => libraryNameDialog(kind, entry), "quiet"),
        button("Remove", () => deleteLibrary(entry), "quiet danger"),
      );
    card.append(controls);
    grid.append(card);
  }
  if (!entries.length)
    grid.append(
      el(
        "div",
        "empty",
        libraryLoading
          ? "Reading your local library…"
          : kind === "profile"
            ? "No saved setups yet. Save your current draft to make switching between desk arrangements easier."
            : "No themes are available. Refresh your library to try again.",
      ),
    );
  panel.append(grid);
  if (!library && !libraryLoading && !libraryError) void refreshLibrary();
}
async function desktopControl(
  action: "pause" | "reload" | "restore" | "shortcut-guide",
): Promise<void> {
  if (desktopBusy || busy) return;
  const wasPaused = loaded?.runtime.stats?.paused === true;
  desktopBusy = true;
  paintHealth();
  let refreshAfter = false;
  try {
    if (
      action === "restore" &&
      !(await confirmAction(
        "Restore your windows and stop Moon?",
        "Moon will stop arranging your desktop and restore the original window positions it retained. Your saved settings and unsaved Settings draft will remain.",
        "Restore windows and stop",
        true,
      ))
    )
      return;
    const snapshot = await request<Desktop>("desktop");
    desktop = snapshot;
    if (action === "pause" && wasPaused !== snapshot.paused) {
      await refreshStatus();
      toast(
        "Moon’s pause state changed. Check the current status and try again.",
      );
      return;
    }
    refreshAfter = action === "pause" || action === "reload";
    await request("desktop-action", {
      generation: snapshot.generation,
      revision: snapshot.revision,
      action,
    });
    if (action === "shortcut-guide") return;
    toast(
      action === "restore"
        ? "Moon has been asked to restore your windows and stop."
        : action === "reload"
          ? "Moon has been asked to read your saved settings."
          : snapshot.paused
            ? "Moon has resumed."
            : "Moon is paused.",
    );
    await refreshStatus();
  } finally {
    desktopBusy = false;
    if (refreshAfter) await refreshDesktop();
    if (active === "About" && !search) {
      const restoreFocus = document.activeElement === document.body;
      paintHealth();
      if (restoreFocus)
        content
          .querySelector<HTMLButtonElement>(`[data-action="${action}"]:enabled`)
          ?.focus();
    }
  }
}
function infoRow(
  title: string,
  detail?: string,
  action?: HTMLElement,
  symbol?: string,
): HTMLElement {
  const row = el("div", "row info-row");
  const copy = el("div", "copy");
  copy.append(el("h3", "", title));
  if (detail) copy.append(el("div", "description", detail));
  if (symbol) row.append(icon(symbol));
  row.append(copy);
  if (action) row.append(action);
  return row;
}

function paintHealth(): void {
  const card = content.querySelector<HTMLElement>(".desktop-health");
  if (!card) return;
  const focused =
    card.querySelector<HTMLButtonElement>("button:focus")?.dataset.action;
  card.replaceChildren();
  const { stats, running, message } = loaded.runtime;
  const paused = stats?.paused === true;
  const suspended = stats?.session_suspended === true;
  const details = [];
  if (!running) details.push(message);
  else {
    const count = stats?.managed_windows;
    if (typeof count === "number")
      details.push(`${count} managed ${count === 1 ? "window" : "windows"}`);
    if (stats?.version && stats.version !== loaded.version)
      details.push(`Running version ${stats.version}`);
    if (suspended)
      details.push("Moon will resume when Windows restores this session.");
    else if (paused)
      details.push("Your windows stay in place until you resume.");
  }
  const refresh = button("Check status", refreshStatus, "quiet");
  refresh.dataset.action = "refresh";
  refresh.prepend(icon("Update"));
  refresh.disabled = desktopBusy;
  const row = infoRow(runtimeLabel(), details.join(" · "), refresh);
  row.querySelector("h3")!.prepend(statusDot());
  card.append(row);
  if (stats?.last_error)
    card.append(el("div", "notice error", String(stats.last_error)));
  if (object(stats?.token).ui_access === false)
    card.append(
      el(
        "p",
        "note",
        "Moon has standard permissions. It may not control windows from apps running as administrator.",
      ),
    );
  const actions = el("div", "actions desktop-controls");
  for (const [label, action] of [
    [paused ? "Resume Moon" : "Pause Moon", "pause"],
    ["Reload saved settings", "reload"],
    ["Restore windows and stop", "restore"],
  ] as const) {
    const control = button(
      label,
      () => desktopControl(action),
      action === "restore" ? "danger" : "",
    );
    control.dataset.action = action;
    control.disabled = !running || suspended || desktopBusy;
    actions.append(control);
  }
  card.append(actions);
  if (focused)
    card
      .querySelector<HTMLButtonElement>(`[data-action="${focused}"]:enabled`)
      ?.focus({ preventScroll: true });
}

function renderGeneral(): void {
  renderOverview();
  renderStartup();
  const layout = section("Focus & movement");
  field(
    layout,
    "Slide between workspaces",
    "Animate workspace changes when Windows animations are on.",
    ["workspace-animation"],
    { type: "checkbox" },
  );
  field(
    layout,
    "Move the pointer with focus",
    "Keep the pointer with the window you focus using a shortcut.",
    ["cursor-jump"],
    { type: "checkbox" },
  );
  field(
    layout,
    "Focus follows the pointer",
    "Focus a window when the pointer moves over it.",
    ["focus-follows-cursor"],
    { type: "checkbox" },
  );
  field(
    layout,
    "Drag tiles by the title bar",
    "Drop on another tile’s center to swap or on its edge to split. Dragging in Overview is always available.",
    ["tile-drag"],
    { type: "checkbox" },
  );
  const space = section("Space between windows");
  field(
    space,
    "Inner gap",
    "Space between neighboring windows, in logical pixels.",
    ["gaps", "inner"],
    { type: "number", min: 0, max: 512 },
  );
  field(
    space,
    "Outer gap",
    "Space along the edge of the desktop, in logical pixels.",
    ["gaps", "outer"],
    { type: "number", min: 0, max: 512 },
  );
  field(
    space,
    "Maximum width for a single tile",
    "Center a lone tile with a width limit of 320–16,384 logical pixels. Enter 0 to use the full available width.",
    ["single-window-max-width"],
    { type: "number", min: 0, minWhenEnabled: 320, max: 16384 },
  );
  const gaming = section("Gaming");
  field(
    gaming,
    "Detect fullscreen games",
    "Use Windows Game Mode to give a fullscreen game its keys and hide Moon on its monitor.",
    ["gaming", "automatic"],
    { type: "checkbox" },
  );
  field(
    gaming,
    "Pass every key to the game",
    "Also release Ctrl + Alt + Shift + F12 during play. To stop Moon, use its tray menu.",
    ["gaming", "pass-every-key"],
    { type: "checkbox" },
  );
  gaming.append(
    button("Manage game rules", () => switchPage("Rules"), "quiet"),
  );
  const note = el("div", "notice");
  note.append(
    el("strong", "", "Always a way back"),
    el(
      "div",
      "",
      "Use the Moon tray menu to quit and restore your windows. Ctrl + Alt + Shift + F12 also restores them whenever the emergency shortcut is enabled.",
    ),
  );
  content.append(note);
}
const lightScheme = matchMedia("(prefers-color-scheme: light)");
lightScheme.addEventListener("change", () => {
  if (draft?.theme === "system") updatePreview();
});
function resolveColor(name: Json, fallback: string): string {
  const color = String(name ?? "");
  const light =
    draft.theme === "light" ||
    (draft.theme === "system" && lightScheme.matches);
  const palette = light
    ? { ...object(draft.palette), ...object(draft["light-palette"]) }
    : object(draft.palette);
  return /^#[\da-f]{6}$/i.test(color)
    ? color
    : String(palette[color] ?? fallback);
}
function updatePreview(): void {
  const preview = document.querySelector<HTMLElement>(".preview");
  if (!preview) return;
  const bar = object(draft.bar);
  const borders = object(draft.borders);
  const miniBar = preview.querySelector<HTMLElement>(".mini-bar")!;
  miniBar.style.background = resolveColor(bar.background, "#141417");
  miniBar.style.color = resolveColor(bar.foreground, "#f0ebe0");
  miniBar.style.fontFamily = `"Moon Symbols", ${CSS.escape(String(bar.font))}, sans-serif`;
  miniBar.style.visibility = bar.enabled ? "visible" : "hidden";
  preview.querySelectorAll<HTMLElement>(".mini-window").forEach((window, i) => {
    const surface = resolveColor(i ? "surface0" : "base", "#fffdf9");
    const start = borders.enabled
      ? resolveColor(i ? borders.unfocused : borders.focused, "#d17a4f")
      : "transparent";
    const end =
      !i && borders.enabled
        ? resolveColor(borders["focused-end"], start)
        : start;
    window.style.borderColor = "transparent";
    window.style.background = `linear-gradient(${surface}, ${surface}) padding-box, linear-gradient(135deg, ${start}, ${end}) border-box`;
    window.style.borderWidth = `${Math.min(Number(borders.width), 6)}px`;
    window.style.borderRadius = `${Math.min(Number(borders.radius), 16)}px`;
  });
}
function renderAppearance(): void {
  const preview = el("div", "preview");
  preview.setAttribute("aria-label", "Illustrative desktop preview");
  const bar = el("div", "mini-bar");
  bar.append(el("span", "", "☾"));
  array(draft.workspaces)
    .slice(0, 4)
    .forEach((value, i) => {
      const workspace = object(value);
      const item = el(
        "span",
        i === 0 ? "active" : "",
        String(workspace.icon || workspace.name),
      );
      item.title = String(workspace.name);
      bar.append(item);
    });
  const layout = el("div", "mini-layout");
  for (let i = 0; i < 2; i++) {
    const window = el("div", "mini-window");
    for (let j = 0; j < 3; j++) window.append(el("div", "mini-line"));
    layout.append(window);
  }
  preview.append(bar, layout, el("div", "preview-caption", "Draft preview"));
  content.append(
    preview,
    el("p", "note preview-note", "Your desktop changes only after saving."),
  );
  content.append(
    el("h2", "", "Desktop theme"),
    el(
      "p",
      "note",
      "Choose colors for the bar and window borders. Settings follows your Windows appearance.",
    ),
  );
  const choices = el("div", "theme-choices");
  choices.setAttribute("role", "group");
  choices.setAttribute("aria-label", "Desktop theme");
  for (const theme of ["light", "dark", "system"]) {
    const b = button(
      theme[0]!.toUpperCase() + theme.slice(1),
      () => {
        stage(["theme"], theme);
        choices
          .querySelectorAll<HTMLButtonElement>("button")
          .forEach((choice) =>
            choice.setAttribute(
              "aria-pressed",
              String(choice.dataset.theme === theme),
            ),
          );
        updatePreview();
      },
      "theme-choice",
    );
    b.setAttribute("aria-pressed", String(draft.theme === theme));
    b.dataset.theme = theme;
    const swatches = el("div", "swatches");
    (theme === "light"
      ? ["#f1ede5", "#d7cfc3", "#9d4b28"]
      : theme === "dark"
        ? ["#141417", "#29292e", "#d17a4f"]
        : ["#f1ede5", "#29292e", "#d17a4f"]
    ).forEach((c) => {
      const s = el("i");
      s.style.background = c;
      swatches.append(s);
    });
    b.prepend(swatches);
    choices.append(b);
  }
  content.append(choices);
  renderLibrary("theme");
  const barCard = section("Desktop bar");
  field(
    barCard,
    "Show the bar",
    "Workspaces and everyday information at a glance.",
    ["bar", "enabled"],
    { type: "checkbox" },
  );
  field(
    barCard,
    "Workspace previews",
    "Hover over a workspace in the bar to preview its layout.",
    ["bar", "workspace-previews"],
    { type: "checkbox" },
  );
  field(
    barCard,
    "Height",
    "Logical pixels. Scales with your display.",
    ["bar", "height"],
    { type: "number", min: 16, max: 160 },
  );
  field(
    barCard,
    "Text size",
    "Adjust readability without changing display scaling.",
    ["bar", "font-size"],
    { type: "number", min: 6, max: 72, step: "any" },
  );
  field(
    barCard,
    "Background material",
    "Availability depends on Windows and transparency preferences.",
    ["bar", "backdrop"],
    { choices: ["none", "mica", "acrylic", "system"] },
  );
  field(
    barCard,
    "Opacity",
    "1 is solid; lower values allow more transparency.",
    ["bar", "opacity"],
    { type: "number", min: 0, max: 1, step: "any" },
  );
  const borderCard = section("Window borders");
  field(
    borderCard,
    "Show borders",
    "A subtle outline makes the focused window easy to find.",
    ["borders", "enabled"],
    { type: "checkbox" },
  );
  field(
    borderCard,
    "Border width",
    "Keep the inner gap at least this width.",
    ["borders", "width"],
    { type: "number", min: 0, max: 32 },
  );
  field(
    borderCard,
    "Corner radius",
    "Round the decorative border corners.",
    ["borders", "radius"],
    { type: "number", min: 0, max: 128 },
  );
  field(
    borderCard,
    "Focused color",
    "A palette name or a six-digit hex color.",
    ["borders", "focused"],
  );
  field(borderCard, "Gradient end", "Use the same color for a solid border.", [
    "borders",
    "focused-end",
  ]);
  field(borderCard, "Unfocused color", "Outline for other visible windows.", [
    "borders",
    "unfocused",
  ]);
  const actions = el("div", "actions");
  resetButton(actions, "Reset bar appearance", ["bar"]);
  resetButton(actions, "Reset borders", ["borders"]);
  content.append(actions);
  updatePreview();
}
// Use the same licensed symbol font as the native bar. Its private-use glyphs
// are not interchangeable with Segoe Fluent Icons or arbitrary system fonts.
const workspaceSymbols = [
  ["Home", "\uf015"],
  ["Work", "\uf0b1"],
  ["Code", "\uf121"],
  ["Terminal", "\uf120"],
  ["Browser", "\uf0ac"],
  ["Chrome", "\uf268"],
  ["Reading", "\uf02d"],
  ["Music", "\uf001"],
  ["Chat", "\uf086"],
  ["Comment", "\uf075"],
  ["Games", "\uf11b"],
  ["Photos", "\uf03e"],
  ["Video", "\uf03d"],
  ["Settings", "\uf013"],
  ["Circle", "\uf10c"],
  ["Files", "\uf07b"],
  ["Mail", "\uf0e0"],
] as const;
function selectControl(
  label: string,
  value: string,
  choices: readonly (readonly [string, string])[],
  changed: (value: string) => void,
): HTMLLabelElement {
  const wrap = el("label", "", label);
  const input = el("select");
  input.setAttribute("aria-label", label);
  for (const [id, title] of choices) {
    const option = el("option", "", title);
    option.value = id;
    input.append(option);
  }
  if (!choices.some(([id]) => id === value)) {
    const option = el("option", "", value || "Custom");
    option.value = value;
    input.append(option);
  }
  input.value = value;
  input.addEventListener("change", () => changed(input.value));
  wrap.append(input);
  return wrap;
}
function symbolControl(
  label: string,
  value: string,
  changed: (value: string) => void,
): HTMLElement {
  const wrap = el("div", "symbol-control");
  const preview = el("span", "symbol-preview moon-symbol", value || "—");
  preview.setAttribute("aria-label", `${label} preview`);
  const input = simple(
    label,
    value,
    (next) => {
      preview.textContent = next || "—";
      changed(next);
    },
    { placeholder: "No icon" },
  );
  input.querySelector("input")!.classList.add("moon-symbol");
  const choose = button(
    "Choose icon",
    () =>
      editorDialog(
        label.startsWith("Icon for workspace")
          ? "Choose a workspace icon"
          : "Choose a bar icon",
        (dialog, close) => {
          dialog.append(
            el(
              "p",
              "note",
              "These symbols are included with Moon and also appear in your desktop bar.",
            ),
          );
          const choices = el("div", "symbol-grid");
          choices.setAttribute("role", "group");
          choices.setAttribute("aria-label", "Included icons");
          const commit = (next: string) => {
            input.querySelector("input")!.value = next;
            preview.textContent = next || "—";
            changed(next);
            close();
          };
          for (const [name, glyph] of workspaceSymbols) {
            const item = button("", () => commit(glyph), "symbol-choice");
            item.setAttribute("aria-label", name);
            item.setAttribute(
              "aria-pressed",
              String(input.querySelector("input")!.value === glyph),
            );
            const symbol = el("span", "moon-symbol", glyph);
            symbol.setAttribute("aria-hidden", "true");
            item.append(symbol, el("span", "", name));
            choices.append(item);
          }
          dialog.append(
            choices,
            el(
              "p",
              "note",
              "You can also type text or an emoji in the icon field. Other custom symbols depend on their font.",
            ),
          );
          const actions = el("div", "actions");
          actions.append(
            button("Cancel", close),
            button("No icon", () => commit("")),
          );
          dialog.append(actions);
        },
      ),
    "quiet",
  );
  wrap.append(preview, input, choose);
  return wrap;
}
type StartupState = { available: boolean; enabled: boolean; message: string };
let startupState: StartupState | undefined;
let startupBusy = false;
let startupRequested: boolean | undefined;
let startupError = "";
async function refreshStartup(): Promise<void> {
  if (startupBusy) return;
  startupBusy = true;
  paintStartup();
  try {
    startupState = await request<StartupState>("startup-status");
    startupError = "";
  } catch (error) {
    startupError = error instanceof Error ? error.message : String(error);
  } finally {
    startupBusy = false;
    paintStartup();
  }
}
function paintStartup(): void {
  const card = document.querySelector<HTMLElement>("#startup-control");
  if (!card) return;
  card.replaceChildren();
  const row = el("div", "row");
  const copy = el("div", "copy");
  const id = "launch-at-signin";
  const label = el("label", "", "Launch Moon when I sign in");
  label.htmlFor = id;
  copy.append(
    label,
    el(
      "div",
      "description",
      startupState?.available
        ? "Changes to this Windows preference take effect immediately."
        : startupState?.message ||
            (startupBusy
              ? "Checking your installed startup preference…"
              : "Startup preference is unavailable."),
    ),
  );
  const control = el("div", "control");
  const input = el("input");
  input.type = "checkbox";
  input.id = id;
  input.setAttribute("role", "switch");
  input.checked = startupRequested ?? startupState?.enabled ?? false;
  input.disabled = startupBusy || !startupState?.available;
  input.addEventListener("change", () => {
    const enabled = input.checked;
    void (async () => {
      if (startupBusy) return;
      startupBusy = true;
      startupRequested = enabled;
      startupError = "";
      paintStartup();
      try {
        startupState = await request<StartupState>("startup-set", { enabled });
      } catch (error) {
        startupError = error instanceof Error ? error.message : String(error);
      } finally {
        startupBusy = false;
        startupRequested = undefined;
        paintStartup();
        document.querySelector<HTMLInputElement>("#launch-at-signin")?.focus();
      }
    })();
  });
  control.append(input);
  row.append(copy, control);
  card.append(row);
  if (startupError) {
    const error = el("div", "notice error", startupError);
    error.setAttribute("role", "alert");
    card.append(error, button("Retry startup status", refreshStartup, "quiet"));
  }
}
function renderStartup(): void {
  const card = section("Startup");
  card.id = "startup-control";
  paintStartup();
  if (!startupState && !startupError && !startupBusy) void refreshStartup();
}
type LocationChoice = {
  id?: string;
  label: string;
  latitude: number;
  longitude: number;
};
let locationBusy = false;
let locationQuery = "";
let locationResults: LocationChoice[] = [];
let locationError = "";
let locationSearched = false;
function chooseWeatherLocation(location: LocationChoice): void {
  if (
    !Number.isFinite(location.latitude) ||
    !Number.isFinite(location.longitude) ||
    Math.abs(location.latitude) > 90 ||
    Math.abs(location.longitude) > 180
  )
    throw new Error(
      "That location did not include valid coordinates. Choose another result.",
    );
  stage(["weather"], {
    ...object(draft.weather),
    latitude: location.latitude,
    longitude: location.longitude,
    location: location.label,
    "interval-seconds": object(draft.weather)["interval-seconds"] ?? 900,
  });
  locationResults = [];
  locationError = "";
  locationSearched = false;
  renderPage();
  toast(`Weather location set to ${location.label} in your draft.`);
}
async function findWeatherLocation(current: boolean): Promise<void> {
  if (locationBusy) return;
  if (!current && !locationQuery.trim()) {
    locationError = "Enter a city or town name.";
    paintWeather();
    return;
  }
  const previousWeather = JSON.stringify(draft.weather);
  const previousSource = loaded.snapshot.source;
  locationBusy = true;
  locationError = "";
  locationResults = [];
  locationSearched = false;
  paintWeather();
  try {
    if (current) {
      const location = await request<LocationChoice>("location-current");
      if (
        busy ||
        previousSource !== loaded.snapshot.source ||
        previousWeather !== JSON.stringify(draft.weather)
      )
        throw new Error(
          "Your weather draft changed while finding your location. Choose your location again.",
        );
      chooseWeatherLocation(location);
    } else {
      const result = await request<{ results: LocationChoice[] }>(
        "location-search",
        { query: locationQuery.trim() },
      );
      locationResults = result.results;
      locationSearched = true;
    }
  } catch (error) {
    locationError = error instanceof Error ? error.message : String(error);
  } finally {
    locationBusy = false;
    paintWeather();
  }
}
function paintWeather(): void {
  const card = document.querySelector<HTMLElement>("#weather-control");
  if (!card) return;
  card.replaceChildren();
  const weather = object(draft.weather);
  const heading = el("div", "list-head");
  heading.append(
    el(
      "h3",
      "",
      draft.weather
        ? String(weather.location || "Custom location")
        : "Weather is off",
    ),
  );
  if (draft.weather)
    heading.append(
      button(
        "Turn weather off",
        () => {
          stage(["weather"], null);
          renderPage();
        },
        "quiet",
      ),
    );
  card.append(
    heading,
    el(
      "p",
      "note",
      "Choose a location for the weather shown in your bar. Location requests only happen when you choose an option below. Save changes to apply it.",
    ),
  );
  const actions = el("div", "actions");
  const current = button(
    locationBusy ? "Finding location…" : "Use current location",
    () => findWeatherLocation(true),
  );
  current.disabled = locationBusy;
  actions.append(
    current,
    button(
      "Windows location settings",
      () => request("location-open-settings"),
      "quiet",
    ),
  );
  card.append(actions);
  const form = el("form", "location-search");
  const search = el("input");
  search.type = "search";
  search.placeholder = "City or town";
  search.setAttribute("aria-label", "City or town");
  search.value = locationQuery;
  search.disabled = locationBusy;
  search.addEventListener("input", () => {
    locationQuery = search.value;
  });
  const submit = el("button", "", "Find city");
  submit.type = "submit";
  submit.disabled = locationBusy;
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void findWeatherLocation(false);
  });
  form.append(search, submit);
  card.append(form);
  if (locationError) {
    const error = el("div", "notice error", locationError);
    error.setAttribute("role", "alert");
    card.append(error);
  }
  const results = el("div", "location-results");
  results.setAttribute("aria-live", "polite");
  if (locationSearched && !locationResults.length)
    results.append(
      el(
        "p",
        "note",
        "No matching places. Try a nearby city or include the country.",
      ),
    );
  for (const location of locationResults)
    results.append(
      button(
        location.label,
        () => chooseWeatherLocation(location),
        "location-choice",
      ),
    );
  card.append(results);
  const credit = el("p", "note source-credit");
  credit.append("Weather data: ");
  const weatherSource = button("Open-Meteo", () =>
    request("location-attribution", { provider: "open-meteo" }),
  );
  weatherSource.title =
    "Weather data and CC BY 4.0 licence (opens your browser)";
  const placesSource = button("GeoNames", () =>
    request("location-attribution", { provider: "geonames" }),
  );
  placesSource.title = "Place names and attribution (opens your browser)";
  credit.append(weatherSource, " (CC BY 4.0) · Places: ", placesSource, ".");
  card.append(credit);
  if (draft.weather) {
    const advanced = el("details");
    advanced.append(el("summary", "", "Coordinates and update interval"));
    field(
      advanced,
      "Latitude",
      "Custom coordinates for the selected location.",
      ["weather", "latitude"],
      { type: "number", min: -90, max: 90, step: "any" },
    );
    field(
      advanced,
      "Longitude",
      "Custom coordinates for the selected location.",
      ["weather", "longitude"],
      { type: "number", min: -180, max: 180, step: "any" },
    );
    advanced
      .querySelectorAll<HTMLInputElement>('input[type="number"]')
      .forEach((input) =>
        input.addEventListener("input", () => {
          if (input.checkValidity()) {
            applyDraft(["weather", "location"], null);
            heading.querySelector("h3")!.textContent = "Custom location";
          }
        }),
      );
    field(
      advanced,
      "Update interval",
      "Seconds between forecasts (at least 60).",
      ["weather", "interval-seconds"],
      { type: "number", min: 60, max: 0xffffffff },
    );
    card.append(advanced);
  }
}
function renderWeather(): void {
  const card = section("Weather location");
  card.id = "weather-control";
  paintWeather();
}
const barKinds = [
  ["logo", "Moon", "☾"],
  ["workspaces", "Workspaces", "{workspaces}"],
  ["clock", "Clock", "{clock}"],
  ["title", "Window title", "{title}"],
  ["state", "Current mode", "{paused}{mode}{direction}"],
  ["media", "Media", "{media}"],
  ["keyboard", "Keyboard", "{keyboard}"],
  ["network", "Network", "{network}"],
  ["memory", "Memory", "{memory}"],
  ["cpu", "CPU", "{cpu}"],
  ["battery", "Battery", "{battery}"],
  ["volume", "Volume", "{volume}"],
  ["weather", "Weather", "{weather}"],
  ["custom", "Custom text", "Moon"],
] as const;
const barActions = [
  ["", "No action"],
  ["overview", "Open window overview"],
  ["cheatsheet", "Show or hide shortcut guide"],
  ["settings", "Open Settings"],
  ["pause", "Pause or resume Moon"],
  ["toggle-direction", "Change split direction"],
  ...layoutActions,
] as const;
function renderBar(): void {
  const toolbar = el("div", "toolbar");
  const existingWidgets = array(get(draft, ["bar", "widgets"]));
  const availableKinds = barKinds.filter(
    ([id]) =>
      id === "custom" ||
      !existingWidgets.some((item) => object(item).id === id),
  );
  let addKind: string = availableKinds[0]![0];
  toolbar.append(
    selectControl(
      "New bar item",
      addKind,
      availableKinds.map(([id, name]) => [id, name]),
      (value) => {
        addKind = value;
      },
    ),
    button("Add bar item", () => {
      const list = clone(array(get(draft, ["bar", "widgets"])));
      const preset = barKinds.find(([id]) => id === addKind)!;
      let id: string = preset[0];
      let suffix = 2;
      while (list.some((item) => object(item).id === id))
        id = `${preset[0]}-${suffix++}`;
      const existingDefault = array(
        object(loaded.snapshot.defaults.bar).widgets,
      ).find((item) => object(item).id === preset[0]);
      list.push({
        ...object(existingDefault),
        id,
        format: preset[2],
        align: "right",
        "interval-seconds": 5,
        "max-width": 300,
      });
      stage(["bar", "widgets"], list);
      renderPage();
    }),
  );
  content.append(toolbar);
  const values = array(get(draft, ["bar", "widgets"]));
  if (!values.length)
    content.append(
      el("div", "card empty", "No bar items. Add an item to build your bar."),
    );
  values.forEach((item, index) => {
    const value = object(item);
    const card = el("details", "card widget-card");
    const name =
      barKinds.find(([id]) => id === value.id)?.[1] ?? String(value.id);
    const summary = el("summary", "widget-summary");
    summary.append(
      el("span", "moon-symbol", String(value.icon || "")),
      el("strong", "", name),
      el("span", "description", String(value.align || "left")),
    );
    card.append(summary);
    const body = el("div", "widget-body");
    const actions = el("div", "actions");
    for (const [title, offset] of [
      ["Move earlier", -1],
      ["Move later", 1],
    ] as const) {
      const move = button(title, () => {
        const next = clone(array(get(draft, ["bar", "widgets"])));
        [next[index], next[index + offset]] = [
          next[index + offset]!,
          next[index]!,
        ];
        stage(["bar", "widgets"], next);
        renderPage();
        const moved =
          document.querySelectorAll<HTMLDetailsElement>(".widget-card")[
            index + offset
          ];
        if (moved) {
          moved.open = true;
          moved.querySelector<HTMLElement>("summary")?.focus();
        }
      });
      move.setAttribute("aria-label", `${title}: ${name}`);
      move.disabled = index + offset < 0 || index + offset >= values.length;
      actions.append(move);
    }
    actions.append(
      button(
        `Remove ${name}`,
        () => {
          stage(
            ["bar", "widgets"],
            array(get(draft, ["bar", "widgets"])).filter((_, i) => i !== index),
          );
          renderPage();
        },
        "quiet danger",
      ),
    );
    body.append(actions);
    const fields = el("div", "fields");
    const update = (key: string, next: Json) =>
      stage(["bar", "widgets", index, key], next);
    fields.append(
      selectControl(
        `Position of ${name}`,
        String(value.align || "left"),
        [
          ["left", "Left"],
          ["center", "Center"],
          ["right", "Right"],
        ],
        (v) => update("align", v),
      ),
      simple(`Text format for ${name}`, value.format ?? "", (v) =>
        update("format", v),
      ),
    );
    const click = String(value.click || "");
    fields.append(
      selectControl(
        `When ${name} is clicked`,
        barActions.some(([id]) => id === click) ? click : "custom",
        [...barActions, ["custom", "Custom command"]],
        (v) => {
          if (v !== "custom") update("click", v || null);
          custom.hidden = v !== "custom";
        },
      ),
    );
    const custom = simple(
      `Custom click command for ${name}`,
      click,
      (v) => update("click", v || null),
      { wide: true },
    );
    custom.hidden = barActions.some(([id]) => id === click);
    fields.append(custom);
    body.append(
      fields,
      el(
        "p",
        "note",
        "Formats can include values such as {clock}, {title}, {cpu}, or {weather}. Optional providers stay hidden when no value is available.",
      ),
    );
    body.append(
      symbolControl(`Icon for ${name}`, String(value.icon || ""), (v) =>
        update("icon", v || null),
      ),
    );
    const style = el("div", "fields");
    for (const [key, label] of [
      ["color", "Text color"],
      ["background", "Background"],
      ["icon-color", "Icon color"],
    ])
      style.append(
        simple(
          `${label} for ${name}`,
          value[key!] ?? "",
          (v) => update(key!, v || null),
          { placeholder: "Default or palette color" },
        ),
      );
    body.append(style);
    const advanced = el("details");
    advanced.append(el("summary", "", "More item settings"));
    field(
      advanced,
      `Maximum width of ${name}`,
      "Logical pixels before text is shortened.",
      ["bar", "widgets", index, "max-width"],
      { type: "number", min: 1, max: 4096 },
    );
    field(
      advanced,
      `Refresh interval for ${name}`,
      "Seconds between custom command updates.",
      ["bar", "widgets", index, "interval-seconds"],
      { type: "number", min: 1, max: 0xffffffff },
    );
    advanced.append(
      simple(`Item ID for ${name}`, value.id!, (v) => update("id", v)),
      simple(
        `Custom output command for ${name}`,
        value.exec ?? "",
        (v) => update("exec", v || null),
        { multiline: true },
      ),
      el(
        "p",
        "note",
        "Custom commands run programs on your PC. Only use commands you trust.",
      ),
    );
    body.append(advanced);
    card.append(body);
    content.append(card);
  });
  renderWeather();
  const advanced = section("Advanced bar configuration");
  jsonEditor(
    advanced,
    "Bar widgets JSON",
    "For configurations that need a raw editor. Existing custom fields are kept when you use the controls above.",
    ["bar", "widgets"],
  );
}
function commonRuleAction(commands: Json[]): {
  action: string;
  workspace: string;
} {
  if (commands.length === 0) return { action: "default", workspace: "" };
  if (commands.length !== 1) return { action: "custom", workspace: "" };
  const command = String(commands[0]);
  if (["set-floating", "set-tiling", "pin", "ignore"].includes(command))
    return { action: command, workspace: "" };
  const match = /^move-to-workspace\s+("(?:[^"\\]|\\.)*"|[^\s"']+)$/.exec(
    command,
  );
  if (match) {
    try {
      return {
        action: "workspace",
        workspace: match[1]!.startsWith('"')
          ? JSON.parse(match[1]!)
          : match[1]!,
      };
    } catch {}
  }
  return { action: "custom", workspace: "" };
}

type WorkspaceLaunch = { workspace: string; apps: string[] };
function workspaceLaunches(): WorkspaceLaunch[] {
  return array(draft["workspace-launch"]) as WorkspaceLaunch[];
}
function orphanedLaunches(values: Json): WorkspaceLaunch[] {
  const names = array(values).map((value) => object(value).name);
  return workspaceLaunches().filter(
    (row) => names.filter((name) => name === row.workspace).length !== 1,
  );
}
function launchName(path: string): string {
  return path
    .split("\\")
    .at(-1)!
    .replace(/\.exe$/i, "");
}
// Mirror moon-core's portable Win32 path checks. The native host validates
// again before saving. Never truncate an executable path to fit a limit.
function validLaunchPath(path: string): boolean {
  if (
    !/^[a-z]:\\/i.test(path) ||
    path.length > 259 ||
    !/\.exe$/i.test(path) ||
    !launchName(path).trim()
  )
    return false;
  return path
    .slice(3)
    .split("\\")
    .every((part) => {
      const base = part.split(".")[0].trimEnd();
      return (
        part.length > 0 &&
        !/[ .]$/.test(part) &&
        !/[\p{Cc}<>:"/|?*]/u.test(part) &&
        !/^(con(in\$|out\$)?|prn|aux|nul|(com|lpt)[1-9¹²³])$/i.test(base)
      );
    });
}
function editWorkspaceApps(
  workspace: string,
  trigger: HTMLButtonElement,
): void {
  const existing = workspaceLaunches();
  const current = existing.find((row) => row.workspace === workspace);
  const other = new Map<string, string>();
  for (const row of existing) {
    if (row !== current)
      for (const app of row.apps)
        other.set(launchName(app).toLowerCase(), row.workspace);
  }
  const limit = Math.min(12, 64 - other.size);
  // Only an unreadable captured path is null. A newly added field starts empty.
  let apps: (string | null)[] = current ? [...current.apps] : limit ? [""] : [];
  editorDialog(`Apps on switch · ${workspace}`, (dialog, close) => {
    dialog.classList.add("launch-dialog");
    let previous: string[] | undefined;
    let pending = false;
    const unavailable = new Set<string>();
    const list = el("div", "launch-list");
    const review = el("div", "launch-review");
    const comparison = el("details");
    const capture = button("Capture tiled apps", async () => {
      if (pending) return;
      if (previous) {
        apps = previous;
        previous = undefined;
        comparison.hidden = true;
        capture.textContent = "Capture tiled apps";
        unavailable.clear();
        paint();
        return;
      }
      waiting(true, "Reading tiled apps from the running desktop…");
      try {
        const paths = await request<Array<string | null>>(
          "capture-workspace-apps",
          { workspace },
        );
        if (!dialog.isConnected) return;
        if (!paths.length) {
          waiting(
            false,
            "No eligible tiles here. Open a tiled window on this workspace or add an app by hand.",
          );
          return;
        }
        previous = apps.map((path) => path ?? "");
        apps = paths;
        capture.textContent = "Restore previous list";
        const old = previous.filter(Boolean);
        comparison.replaceChildren(
          el(
            "summary",
            "",
            old.length
              ? `Previous list · ${old.map(launchName).join(" → ")}`
              : "Previous list · No apps",
          ),
        );
        const entries = el("ol");
        for (const path of old) entries.append(el("li", "", path));
        comparison.append(entries);
        comparison.open = false;
        comparison.hidden = !old.length;
        waiting(false);
        paint(0);
      } catch (error) {
        if (dialog.isConnected)
          waiting(
            false,
            error instanceof Error ? error.message : String(error),
          );
      }
    });
    comparison.hidden = true;
    review.append(capture, comparison);
    const message = el("div", "note");
    message.id = "launch-message";
    message.setAttribute("aria-live", "polite");
    const add = button("Add app", () => {
      apps.push("");
      paint(apps.length - 1);
    });
    const apply = button(
      "Update draft",
      async () => {
        if (pending || !validate() || !apps.every((path) => path !== null))
          return;
        if (previous && apps.length) {
          waiting(true, "Checking local executable paths…");
          try {
            const checks = await request<boolean[]>("check-workspace-apps", {
              apps,
            });
            if (!dialog.isConnected) return;
            apps.forEach((path, i) => {
              if (checks[i] !== true) unavailable.add(path);
            });
            waiting(false);
            if (apply.disabled) {
              list
                .querySelector<HTMLInputElement>("[aria-invalid=true]")
                ?.focus();
              return;
            }
          } catch (error) {
            if (dialog.isConnected)
              waiting(
                false,
                error instanceof Error ? error.message : String(error),
              );
            return;
          }
        }
        const rows = existing.filter((row) => row !== current);
        if (apps.length)
          rows.splice(current ? existing.indexOf(current) : rows.length, 0, {
            workspace,
            apps,
          });
        stage(["workspace-launch"], rows);
        close();
        renderPage();
        document.getElementById(trigger.id)?.focus();
      },
      "primary",
    );
    function waiting(active: boolean, notice?: string): void {
      pending = active;
      list.inert = active;
      capture.disabled = active;
      if (active) {
        add.disabled = apply.disabled = true;
      } else validate();
      if (notice) {
        message.classList.toggle("danger", !active);
        message.textContent = notice;
        if (!active) (previous ? apply : capture).focus();
      }
    }
    function validate(): boolean {
      const seen = new Set<string>();
      const tooMany = apps.length > limit;
      let detail = tooMany
        ? limit === 12
          ? "Keep up to 12 apps per workspace. Remove extra rows before updating the draft."
          : `Keep up to ${limit} here to stay within 64 apps across all workspaces.`
        : "";
      for (const [index, input] of list.querySelectorAll("input").entries()) {
        const path = input.value;
        const name = launchName(path);
        const key = name.toLowerCase();
        const conflict = other.get(key);
        let reason = "";
        if (apps[index] === null || unavailable.has(path))
          reason =
            "Moon couldn’t read a local executable. Browse for the app or remove this row.";
        else if (!validLaunchPath(path))
          reason =
            "Enter a full drive-letter path to an .exe file, up to 259 characters, without quotes or arguments.";
        else if (conflict)
          reason = `${name} is already assigned to ${conflict}. Each app name can appear only once.`;
        else if (seen.has(key))
          reason = `${name} is already in this list. Each app name can appear only once.`;
        input.setCustomValidity(reason);
        const issue = list.querySelector<HTMLElement>(
          `#launch-issue-${index}`,
        )!;
        if (reason && (path || apps[index] === null)) {
          input.setAttribute("aria-invalid", "true");
          input.setAttribute("aria-describedby", issue.id);
          issue.textContent = reason;
          issue.hidden = false;
          detail ||= `Check app ${index + 1} before updating the draft.`;
        } else {
          input.removeAttribute("aria-invalid");
          input.setAttribute("aria-describedby", message.id);
          issue.textContent = "";
          issue.hidden = true;
        }
        seen.add(key);
      }
      message.textContent =
        detail ||
        (apps.length >= limit
          ? limit === 12
            ? "You can choose up to 12 apps per workspace."
            : "You can choose up to 64 apps across all workspaces."
          : previous
            ? "Review the tile order and paths. Update draft replaces this workspace’s list. Nothing opens until you save and select the workspace."
            : "Choose trusted .exe files without quotes or arguments. Each app name can appear only once.");
      message.classList.toggle("danger", Boolean(detail));
      add.disabled = apps.length >= limit || apps.some((path) => !path);
      apply.disabled =
        Boolean(detail) ||
        apps.some((path) => !path) ||
        JSON.stringify(current?.apps ?? []) === JSON.stringify(apps);
      return !apply.disabled;
    }
    function paint(focus?: number): void {
      list.replaceChildren();
      apps.forEach((app, index) => {
        const row = el("div", "launch-row");
        const input = el("input", "path");
        input.value = app ?? "";
        input.required = true;
        input.spellcheck = false;
        input.autocomplete = "off";
        input.placeholder = previous
          ? "Choose a local .exe file"
          : "C:\\Program Files\\Code\\Code.exe";
        input.setAttribute("aria-label", `App ${index + 1} path`);
        input.setAttribute("aria-describedby", message.id);
        input.addEventListener("input", () => {
          apps[index] = input.value;
          unavailable.delete(input.value);
          validate();
        });
        const actions = el("div", "actions");
        const browse = button("Browse", async () => {
          dialog.inert = true;
          try {
            const path = await request<string | null>("pick-workspace-app");
            if (!dialog.isConnected) return;
            if (path !== null) {
              apps[index] = input.value = path;
              unavailable.delete(path);
            }
            validate();
          } catch (error) {
            message.classList.add("danger");
            message.textContent =
              error instanceof Error ? error.message : String(error);
          } finally {
            dialog.inert = false;
            input.focus();
          }
        });
        browse.setAttribute("aria-label", `Browse for app ${index + 1}`);
        actions.append(browse);
        for (const direction of [-1, 1]) {
          const next = index + direction;
          const move = button(direction < 0 ? "↑" : "↓", () => {
            [apps[index], apps[next]] = [apps[next], apps[index]];
            paint(next);
          });
          move.disabled = next < 0 || next >= apps.length;
          move.title = `Move app ${index + 1} ${direction < 0 ? "up" : "down"}`;
          move.setAttribute("aria-label", move.title);
          actions.append(move);
        }
        const remove = button(
          "Remove",
          () => {
            apps.splice(index, 1);
            paint(Math.min(index, apps.length - 1));
          },
          "quiet danger",
        );
        remove.setAttribute("aria-label", `Remove app ${index + 1}`);
        actions.append(remove);
        const issue = el("div", "note danger launch-issue");
        issue.id = `launch-issue-${index}`;
        row.append(
          el("span", "note", String(index + 1)),
          input,
          actions,
          issue,
        );
        list.append(row);
      });
      validate();
      if (focus !== undefined)
        (list.querySelectorAll("input")[focus] ?? add).focus();
    }
    const actions = el("div", "actions");
    actions.append(add, button("Cancel", close, "quiet"), apply);
    dialog.append(
      el(
        "p",
        "",
        "When you select this workspace, Moon reuses windows or opens apps through Explorer with regular permissions. The list sets the initial tile order. A matching app rule can send a window to another workspace.",
      ),
      review,
      list,
      message,
      actions,
    );
    paint();
  });
}

function renderWorkspaces(): void {
  renderLibrary("profile");
  const values = array(draft.workspaces);
  const hasInvalidNames = () =>
    [...invalidFields.keys()].some(
      (key) => (JSON.parse(key) as Path)[0] === "workspaces",
    );
  const toolbar = el("div", "toolbar");
  toolbar.append(
    el(
      "p",
      "note",
      `${values.length} ${values.length === 1 ? "workspace" : "workspaces"} · Order follows the desktop bar.`,
    ),
    button("Add workspace", () => {
      if (hasInvalidNames()) return reviewErrors();
      let name = values.length + 1;
      while (values.some((v) => object(v).name === String(name))) name++;
      stage(["workspaces"], [...values, { name: String(name) }]);
      renderPage();
    }),
  );
  content.append(toolbar);
  values.forEach((entry, index) => {
    const value = object(entry);
    const row = workspaceLaunches().find((row) => row.workspace === value.name);
    const card = el("div", "card list-card");
    const head = el("div", "list-head");
    head.append(el("h3", "", `Workspace ${index + 1}`));
    const actions = el("div", "actions");
    for (const [label, direction] of [
      ["Move up", -1],
      ["Move down", 1],
    ] as const) {
      const b = button(direction < 0 ? "↑" : "↓", () => {
        if (hasInvalidNames()) return reviewErrors();
        const list = clone(array(draft.workspaces));
        [list[index], list[index + direction]] = [
          list[index + direction]!,
          list[index]!,
        ];
        stage(["workspaces"], list);
        renderPage();
      });
      b.title = label;
      b.setAttribute("aria-label", `${label}: workspace ${String(value.name)}`);
      b.disabled = index + direction < 0 || index + direction >= values.length;
      actions.append(b);
    }
    const remove = button(
      "Remove",
      async () => {
        if (hasInvalidNames()) return reviewErrors();
        if (
          await confirmAction(
            "Remove this workspace?",
            (row ? "This also removes its list of apps on switch. " : "") +
              "Windows on this workspace move to a remaining workspace when you save. Shortcuts and rules that name it must be updated too.",
            "Remove workspace",
            true,
          )
        ) {
          stage(
            ["workspaces"],
            array(draft.workspaces).filter((_, i) => i !== index),
          );
          if (row)
            applyDraft(
              ["workspace-launch"],
              workspaceLaunches().filter(
                (item) => item.workspace !== value.name,
              ),
            );
          renderPage();
        }
      },
      "quiet danger",
    );
    remove.disabled = values.length <= 1;
    actions.append(remove);
    head.append(actions);
    const fields = el("div", "fields");
    const set = (key: string, v: Json) => stage(["workspaces", index, key], v);
    const launch = button("Apps on switch", () => {
      if (hasInvalidNames()) return reviewErrors();
      editWorkspaceApps(String(value.name), launch);
    });
    launch.id = `workspace-apps-${index}`;
    const launchSummary = el("div", "workspace-apps");
    launchSummary.append(launch);
    if (row)
      launchSummary.append(
        el("span", "note", row.apps.map(launchName).join(" · ")),
      );
    const path = ["workspaces", index, "name"];
    const fieldKey = JSON.stringify(path);
    const name = simple(
      "Name",
      invalidFields.get(fieldKey) ?? value.name!,
      (next) => {
        rememberDraft();
        const wasInvalid = invalidFields.has(fieldKey);
        if (
          !next.trim() ||
          values.some((item, i) => i !== index && object(item).name === next)
        ) {
          invalidFields.set(fieldKey, next);
          validateName();
          updateFooter();
          if (!wasInvalid) paintLibrary("profile");
          return;
        }
        // A transient duplicate while typing must never transfer another
        // workspace's launch list. Commit both fields as one undo step.
        if (row)
          applyDraft(
            ["workspace-launch"],
            workspaceLaunches().map((item) =>
              item.workspace === value.name
                ? { ...item, workspace: next }
                : item,
            ),
          );
        applyDraft(path, next);
        validateName();
        if (wasInvalid) paintLibrary("profile");
      },
    );
    const input = name.querySelector("input")!;
    const error = el("span", "danger");
    error.id = `workspace-name-error-${index}`;
    name.append(error);
    input.dataset.fieldPath = fieldKey;
    input.setAttribute("aria-label", "Name");
    input.setAttribute("aria-describedby", error.id);
    fieldPages.set(fieldKey, active);
    function validateName() {
      const invalid = invalidFields.has(fieldKey);
      error.textContent = invalid
        ? "Choose a unique, non-empty workspace name."
        : "";
      error.hidden = !invalid;
      input.setCustomValidity(error.textContent);
      input.setAttribute("aria-invalid", String(invalid));
      launch.setAttribute("aria-label", `Apps on switch for ${value.name}`);
    }
    validateName();
    fields.append(
      name,
      simple("Color", value.color ?? "", (v) => set("color", v || null), {
        placeholder: "Palette name or #d17a4f",
      }),
      simple("Monitor", value.monitor ?? "", (v) => set("monitor", v || null), {
        placeholder: "Automatic",
      }),
    );
    card.append(
      head,
      symbolControl(
        `Icon for workspace ${String(value.name)}`,
        String(value.icon || ""),
        (v) => set("icon", v || null),
      ),
      fields,
      launchSummary,
    );
    content.append(card);
  });
  resetButton(content, "Restore default workspaces", ["workspaces"]);
}
function renderShortcuts(): void {
  const feedback = section("On screen");
  const guide = el("div", "row");
  const copy = el("div", "copy");
  copy.append(
    el("strong", "", "Shortcut guide"),
    el(
      "div",
      "description",
      "Keep a read-only guide above your apps on every workspace. Drag its title to move it.",
    ),
  );
  const toggle = button("Show or hide guide", () =>
    desktopControl("shortcut-guide"),
  );
  toggle.id = "shortcut-guide";
  guide.append(copy, toggle);
  feedback.append(guide);
  field(
    feedback,
    "Show shortcut overlay",
    "Briefly show the keys and action in the center of the screen when you use a Moon shortcut. Useful for screen recordings.",
    ["shortcut-overlay"],
    { type: "checkbox" },
  );
  renderShortcutHelp(content);
  content.append(
    el("h2", "", "Edit saved shortcuts"),
    el(
      "p",
      "note",
      "These are your default-mode settings, including unsaved edits. The available shortcuts above come from the running desktop.",
    ),
  );
  content.append(
    el(
      "div",
      "notice",
      "Use a key chord such as alt+shift+h. Add one command per line. Clearing all commands disables that shortcut. General → Gaming controls whether to release the emergency shortcut during play.",
    ),
  );
  const toolbar = el("div", "toolbar");
  const filter = el("input", "search");
  filter.placeholder = "Filter shortcuts";
  filter.setAttribute("aria-label", "Filter shortcuts");
  toolbar.append(
    filter,
    button("Add shortcut", () => {
      const panel = el("div", "card list-card");
      const fields = el("div", "fields");
      let chord = "";
      const choices = [
        ["focus left", "Focus the window on the left"],
        ["focus right", "Focus the window on the right"],
        ["focus up", "Focus the window above"],
        ["focus down", "Focus the window below"],
        ...layoutActions,
        ["named-scratchpad", "Show or hide a named scratchpad window"],
        ["", "Custom commands"],
      ] as const;
      const commands = simple(
        "Commands",
        "focus left",
        (value) => {
          action.querySelector("select")!.value = choices.some(
            ([command]) => command === value,
          )
            ? value
            : "";
        },
        { wide: true, multiline: true },
      );
      const editor = commands.querySelector("textarea")!;
      const named = simple("Scratchpad name", "", updateName, {
        placeholder: "Terminal",
        wide: true,
      });
      const nameField = named.querySelector("input")!;
      const hint = el("span", "note");
      nameField.setAttribute("aria-label", "Scratchpad name");
      named.append(hint);
      named.hidden = true;
      function updateName(): void {
        const name = nameField.value.trim();
        const error = scratchpadNameError(name);
        nameField.setCustomValidity(error);
        nameField.setAttribute("aria-invalid", String(!!name && !!error));
        hint.textContent =
          name && error
            ? error
            : "Assign this name to a stashed window in Overview each time Moon starts.";
        nameField.setAttribute("aria-description", hint.textContent);
        editor.value = error ? "" : `scratchpad toggle ${name}`;
      }
      const action = selectControl(
        "Shortcut action",
        editor.value,
        choices,
        (value) => {
          const chosen = value === "named-scratchpad";
          named.hidden = !chosen;
          editor.readOnly = chosen;
          if (chosen) {
            updateName();
            nameField.focus();
          } else if (value) editor.value = value;
          else editor.focus();
        },
      );
      fields.append(
        simple("Key chord", "", (v) => (chord = v), {
          placeholder: "alt+shift+x",
        }),
        action,
        named,
        commands,
      );
      panel.append(
        fields,
        button(
          "Add",
          () => {
            if (!named.hidden && !nameField.reportValidity()) return;
            const key = chord.trim();
            if (!key) throw new Error("Enter a key chord.");
            if (Object.hasOwn(object(draft.bindings), key))
              throw new Error(
                "That shortcut already exists. Edit its row below.",
              );
            stage(
              ["bindings", key],
              editor.value
                .split("\n")
                .map((s) => s.trim())
                .filter(Boolean),
            );
            renderPage();
          },
          "primary",
        ),
      );
      toolbar.after(panel);
      panel.querySelector("input")?.focus();
    }),
  );
  content.append(toolbar);
  const card = section("Keyboard shortcuts");
  const renderRows = () => {
    card.replaceChildren();
    const entries = Object.entries(object(draft.bindings)).filter(([key, v]) =>
      `${key} ${JSON.stringify(v)}`
        .toLowerCase()
        .includes(filter.value.toLowerCase()),
    );
    entries.forEach(([chord, values]) => {
      const row = el("div", "shortcut-row");
      row.append(el("div", "", chord));
      const commands = el("textarea");
      commands.value = array(values).join("\n");
      commands.setAttribute("aria-label", `Commands for ${chord}`);
      commands.addEventListener("input", () =>
        stage(
          ["bindings", chord],
          commands.value
            .split("\n")
            .map((v) => v.trim())
            .filter(Boolean),
        ),
      );
      row.append(
        commands,
        button("Reset", () => resetField(["bindings", chord]), "quiet"),
      );
      card.append(row);
    });
    if (!entries.length)
      card.append(el("div", "empty", "No shortcuts match your search."));
  };
  filter.addEventListener("input", renderRows);
  renderRows();
  resetButton(content, "Restore all default shortcuts", ["bindings"]);
}
function personalRules(): Json[] {
  const edit = edits.find(
    (e) => e.op === "set" && e.path.length === 1 && e.path[0] === "rules",
  );
  return edit?.op === "set"
    ? array(edit.value)
    : array(loaded.snapshot.overrides.rules);
}
function libraryDraft() {
  // Only personal assignments can constrain a profile's workspace names.
  // Moon resolves the built-in assignments against the workspaces at save time.
  const { "workspace-launch": _localApps, ...settings } = draft;
  return { ...settings, rules: personalRules() };
}
function renderRules(): void {
  const rules = personalRules();
  // Removing a row shifts the following rules. Only reuse the saved state
  // when the rest of the rule still matches.
  const signature = (entry: Json) => {
    const { enabled: _enabled, ...content } = object(entry);
    return JSON.stringify(content);
  };
  const savedRules = array(loaded.snapshot.overrides.rules);
  const signatures = savedRules.map(signature);
  const toolbar = el("div", "toolbar");
  function addRule(game: boolean): void {
    stage(
      ["rules"],
      [
        ...personalRules(),
        {
          ...(game ? { "game-mode": "always" } : {}),
          commands: game ? [] : ["set-floating"],
          matches: [{ process: { equals: "" } }],
        },
      ],
    );
    renderPage();
    content
      .querySelector<HTMLInputElement>(
        '.list-card:last-child input[placeholder="e.g. Code or Arc"]',
      )
      ?.focus();
  }
  const actions = el("div", "actions");
  actions.append(
    button("Add game", () => addRule(true)),
    button("Add rule", () => addRule(false), "primary"),
  );
  toolbar.append(
    el(
      "p",
      "note",
      `${rules.length} personal ${rules.length === 1 ? "rule" : "rules"}`,
    ),
    actions,
  );
  content.append(toolbar);
  if (!rules.length)
    content.append(
      el(
        "div",
        "card empty",
        "No personal rules yet. Add one to place an app in a workspace, keep it floating, or leave it unmanaged.",
      ),
    );
  rules.forEach((entry, index) => {
    const rule = object(entry);
    const card = el("div", "card list-card");
    const head = el("div", "list-head");
    const toggle = el("label", "rule-toggle");
    const enabled = el("input");
    enabled.type = "checkbox";
    enabled.checked = rule.enabled !== false;
    enabled.setAttribute("aria-label", `Enabled for rule ${index + 1}`);
    const status = el("p", "note rule-status");
    status.id = `rule-status-${index}`;
    status.setAttribute("aria-live", "polite");
    enabled.setAttribute("aria-describedby", status.id);
    const key = signature(entry);
    const saved = object(
      savedRules[signatures[index] === key ? index : signatures.indexOf(key)],
    );
    const describe = () => {
      status.hidden = enabled.checked && saved.enabled !== false;
      status.textContent = enabled.checked
        ? saved.enabled === false
          ? "Save changes to turn this rule back on."
          : ""
        : saved.enabled === false
          ? "Moon skips this rule. You can still edit it."
          : "Save changes to skip this rule’s commands and game setting.";
    };
    enabled.addEventListener("change", () => {
      update({ enabled: enabled.checked });
      describe();
    });
    describe();
    toggle.append(enabled, document.createTextNode("Enabled"));
    head.append(
      el("h3", "", `Rule ${index + 1}`),
      toggle,
      button(
        "Remove",
        () => {
          stage(
            ["rules"],
            personalRules().filter((_, i) => i !== index),
          );
          renderPage();
        },
        "quiet danger",
      ),
    );
    card.append(head, status);
    const update = (changed: Obj) => {
      const next = clone(personalRules());
      const value = { ...object(next[index]), ...changed };
      if (value["game-mode"] === null) delete value["game-mode"];
      if (changed.enabled === true && saved.enabled === undefined)
        delete value.enabled;
      next[index] = value;
      stage(["rules"], next);
      const commandInput = card.querySelector<HTMLTextAreaElement>("textarea");
      if (changed.commands && commandInput)
        commandInput.value = array(changed.commands).join("\n");
    };
    const fields = el("div", "fields");
    fields.append(
      selectControl(
        "Game mode",
        String(rule["game-mode"] ?? "auto"),
        [
          ["auto", "Automatic"],
          ["always", "Always for this app"],
          ["never", "Never for this app"],
        ],
        (value) => update({ "game-mode": value === "auto" ? null : value }),
      ),
    );
    const behavior = commonRuleAction(array(rule.commands));
    const workspaceNames = array(draft.workspaces).map((value) =>
      String(object(value).name),
    );
    let destination = behavior.workspace || workspaceNames[0] || "1";
    const advanced = el("details");
    advanced.open = behavior.action === "custom";
    advanced.append(
      el("summary", "", "Advanced commands"),
      el(
        "p",
        "note",
        "Custom command sequences are preserved. Changing the behavior above replaces only this rule’s commands.",
      ),
    );
    fields.append(
      selectControl(
        "App behavior",
        behavior.action,
        [
          ["default", "Use normal placement"],
          ["workspace", "Place in a workspace"],
          ["set-floating", "Keep floating"],
          ["set-tiling", "Keep tiled"],
          ["pin", "Pin across workspaces"],
          ["ignore", "Leave unmanaged"],
          ["custom", "Custom commands"],
        ],
        (value) => {
          destinationField.hidden = value !== "workspace";
          advanced.open = value === "custom";
          if (value !== "custom")
            update({
              commands:
                value === "default"
                  ? []
                  : [
                      value === "workspace"
                        ? `move-to-workspace ${JSON.stringify(destination)}`
                        : value,
                    ],
            });
        },
      ),
    );
    const destinationField = selectControl(
      "Destination workspace",
      destination,
      workspaceNames.map((name) => [name, `Workspace ${name}`]),
      (value) => {
        destination = value;
        update({ commands: [`move-to-workspace ${JSON.stringify(value)}`] });
      },
    );
    destinationField.hidden = behavior.action !== "workspace";
    fields.append(destinationField);
    card.append(fields);
    advanced.append(
      simple(
        "Commands · one per line",
        array(rule.commands).join("\n"),
        (v) =>
          update({
            commands: v
              .split("\n")
              .map((s) => s.trim())
              .filter(Boolean),
          }),
        { wide: true, multiline: true, placeholder: "move-to-workspace 2" },
      ),
    );
    card.append(advanced);
    array(rule.matches).forEach((entry, matchIndex) => {
      const match = object(entry);
      const group = el("details");
      const appOnly =
        Object.keys(match).length === 1 &&
        Object.keys(object(match.process)).length === 1 &&
        typeof object(match.process).equals === "string";
      group.open = !appOnly;
      let primaryApp: HTMLLabelElement | undefined;
      if (appOnly) {
        const app = simple(
          "App name",
          object(match.process).equals!,
          (value) => {
            const matches = clone(
              array(object(personalRules()[index]).matches),
            );
            matches[matchIndex] = {
              ...object(matches[matchIndex]),
              process: {
                ...object(object(matches[matchIndex]).process),
                equals: value,
              },
            };
            update({ matches });
          },
          { placeholder: "e.g. Code or Arc" },
        );
        primaryApp = app;
        const executable = el("input");
        executable.type = "file";
        executable.accept = ".exe";
        executable.hidden = true;
        executable.addEventListener("change", () => {
          const file = executable.files?.[0];
          const input = app.querySelector("input");
          if (file && input) {
            input.value = file.name.replace(/\.exe$/i, "");
            input.dispatchEvent(new Event("input", { bubbles: true }));
          }
        });
        card.append(
          executable,
          button("Choose an executable…", () => executable.click(), "quiet"),
        );
        card.append(
          app,
          el(
            "p",
            "note",
            "Use the app’s executable name, with or without .exe. Matching ignores ASCII letter case. For window titles, classes or patterns, expand the conditions below.",
          ),
        );
      }
      group.append(
        el(
          "summary",
          "",
          `Match ${matchIndex + 1} · ${matchIndex ? "or" : "when"} these conditions match`,
        ),
      );
      const matchFields = el("div", "fields");
      for (const key of ["process", "class", "title"]) {
        const matcher = object(match[key]);
        const mode =
          Object.keys(matcher).find((k) => matcher[k] !== null) ?? "equals";
        const label = el(
          "label",
          "",
          `${key[0]!.toUpperCase()}${key.slice(1)} matching`,
        );
        const select = el("select");
        ["equals", "regex", "not-regex"].forEach((v) => {
          const opt = el(
            "option",
            "",
            v === "equals"
              ? "Equals"
              : v === "regex"
                ? "Matches expression"
                : "Does not match expression",
          );
          opt.value = v;
          select.append(opt);
        });
        select.value = mode;
        const setMatcher = (newMode: string, text: string) => {
          const matches = clone(array(object(personalRules()[index]).matches));
          const next = object(matches[matchIndex]);
          if (text) next[key] = { [newMode]: text };
          else delete next[key];
          update({ matches });
        };
        const textInput = simple(
          `${key} value`,
          matcher[mode] ?? "",
          (v) => setMatcher(select.value, v),
          {
            placeholder:
              key === "process" ? "e.g. Code" : "Leave blank to ignore",
          },
        );
        select.addEventListener("change", () =>
          setMatcher(select.value, textInput.querySelector("input")!.value),
        );
        label.append(select);
        matchFields.append(label, textInput);
      }
      group.addEventListener("toggle", () => {
        const current = object(
          array(object(personalRules()[index]).matches)[matchIndex],
        );
        if (primaryApp) {
          primaryApp.hidden =
            group.open || typeof object(current.process).equals !== "string";
          primaryApp.querySelector("input")!.value = String(
            object(current.process).equals || "",
          );
        }
        if (group.open) {
          for (const [position, key] of [
            "process",
            "class",
            "title",
          ].entries()) {
            const matcher = object(current[key]);
            const mode =
              Object.keys(matcher).find((name) => matcher[name] !== null) ||
              "equals";
            matchFields.querySelectorAll("select")[position]!.value = mode;
            matchFields.querySelectorAll("input")[position]!.value = String(
              matcher[mode] || "",
            );
          }
        }
      });
      group.append(
        matchFields,
        button(
          "Remove match",
          () => {
            update({
              matches: array(object(personalRules()[index]).matches).filter(
                (_, i) => i !== matchIndex,
              ),
            });
            renderPage();
          },
          "quiet danger",
        ),
      );
      card.append(group);
    });
    card.append(
      button(
        "Add alternative match",
        () => {
          update({
            matches: [
              ...array(object(personalRules()[index]).matches),
              { process: { equals: "" } },
            ],
          });
          renderPage();
        },
        "quiet",
      ),
    );
    content.append(card);
  });
  const builtIn = section("Built-in app behavior");
  const details = el("details");
  details.append(el("summary", "", "View the rules Moon provides"));
  const list = el("div");
  array(loaded.snapshot.defaults.rules).forEach((value) => {
    const rule = object(value);
    const row = el("div", "row");
    row.append(
      el("div", "copy", array(rule.commands).join(", ")),
      el(
        "div",
        "description",
        `${array(rule.matches).length} app or window matches`,
      ),
    );
    list.append(row);
    const pre = el("pre", "path", JSON.stringify(rule.matches, null, 2));
    list.append(pre);
  });
  details.append(list);
  builtIn.append(details);
}
function jsonEditor(
  parent: HTMLElement,
  title: string,
  hint: string,
  path: Path,
): void {
  const details = el("details");
  details.append(el("summary", "", title), el("p", "note", hint));
  const input = el("textarea");
  const fieldKey = JSON.stringify(path);
  input.dataset.fieldPath = fieldKey;
  fieldPages.set(fieldKey, active);
  input.className = "path";
  input.style.width = "100%";
  input.style.minHeight = "150px";
  input.value =
    invalidFields.get(JSON.stringify(path)) ??
    JSON.stringify(get(draft, path), null, 2);
  input.setAttribute("aria-label", title);
  const error = el("div", "description");
  error.id = `field-${++nextField}-error`;
  input.setAttribute("aria-describedby", error.id);
  error.setAttribute("role", "alert");
  const invalidMessage =
    path[0] === "workspaces" && workspaceLaunches().length
      ? "Enter valid JSON and preserve the names of workspaces with apps on switch. Use Workspaces to rename or remove them."
      : "Enter valid JSON. This field has not been added to your changes.";
  if (invalidFields.has(fieldKey)) {
    input.setAttribute("aria-invalid", "true");
    input.setCustomValidity(invalidMessage);
    error.textContent = invalidMessage;
    details.open = true;
  }
  input.addEventListener("input", () => {
    rememberDraft();
    try {
      const value = JSON.parse(input.value) as Json;
      if (path[0] === "workspaces" && orphanedLaunches(value).length)
        throw new Error(invalidMessage);
      invalidFields.delete(JSON.stringify(path));
      applyDraft(path, value);
      error.textContent = "";
      input.setCustomValidity("");
      input.removeAttribute("aria-invalid");
    } catch {
      invalidFields.set(JSON.stringify(path), input.value);
      updateFooter();
      error.textContent = invalidMessage;
      input.setCustomValidity(error.textContent);
      input.setAttribute("aria-invalid", "true");
    }
  });
  details.append(input, error);
  parent.append(details);
}
function renderAdvanced(): void {
  const typography = section("Bar text & colors");
  field(
    typography,
    "Font family",
    "Moon includes JetBrainsMono Nerd Font for bar text and Symbols Nerd Font for icons.",
    ["bar", "font"],
  );
  field(typography, "Bar background", "A palette name or hex color.", [
    "bar",
    "background",
  ]);
  field(typography, "Bar text", "A palette name or hex color.", [
    "bar",
    "foreground",
  ]);
  const colors = section("Color palettes");
  for (const key of ["palette", "light-palette"]) {
    const details = el("details");
    details.append(
      el("summary", "", key === "palette" ? "Dark palette" : "Light palette"),
    );
    Object.keys(object(draft[key])).forEach((name) =>
      field(details, name, "", [key, name], { type: "color" }),
    );
    colors.append(details);
  }
  const everyday = section("Everyday controls");
  everyday.classList.add("actions", "list-card");
  everyday.append(
    button("Arrange bar items and weather", () => switchPage("Bar")),
    button("Workspace names and icons", () => switchPage("Workspaces")),
    button("App placement rules", () => switchPage("Rules")),
  );
  const advanced = section("Structured settings");
  content.append(
    el(
      "p",
      "note",
      "These advanced editors use JSON values; Moon saves them into your existing TOML file. Invalid changes are rejected. Commands may launch programs, so only add commands you trust.",
    ),
  );
  jsonEditor(
    advanced,
    "Monitor overrides",
    "Set gaps and bar preferences for named monitors.",
    ["monitors"],
  );
  jsonEditor(
    advanced,
    "Bar widgets",
    "Reorder widgets or change their format, alignment, icons, and actions.",
    ["bar", "widgets"],
  );
  jsonEditor(
    advanced,
    "Workspace details",
    "Includes optional per-workspace gaps. Normal names and icons are also available on the Workspaces page.",
    ["workspaces"],
  );
  jsonEditor(advanced, "Key modes", "Named sets of keyboard shortcuts.", [
    "modes",
  ]);
  jsonEditor(
    advanced,
    "Command aliases",
    "Give a sequence of commands a name.",
    ["aliases"],
  );
  jsonEditor(
    advanced,
    "Lifecycle commands",
    "Commands run at startup, shutdown, and reload.",
    ["hooks"],
  );
  const actions = section("Configuration file");
  const row = el("div", "row");
  row.append(
    el("div", "path", loaded.path),
    button("Open file", () => request("open-config")),
  );
  actions.append(row);
}
async function refreshStatus(): Promise<void> {
  const runtime = await request<Loaded["runtime"]>("status");
  loaded.runtime = runtime;
  updateStatus();
  paintHealth();
  if (active === "General" && !search) paintOverview();
}
type UpdateStatus = {
  version: string;
  architecture: "x64" | "arm64";
  machine: boolean;
  state: keyof typeof updateStates;
  next_ms: number | null;
};
const updateStates = {
  waiting: "Waiting for the first automatic check.",
  current: "No update was due at the last automatic check.",
  installing: "Moon started the installer.",
  pending:
    "Moon needs to finish switching versions before another update can start. Leave Moon running with your desktop unlocked and idle.",
  finishing:
    "Moon has started successfully. The updater will finish cleaning up the previous version before the next automatic check.",
  retry: "The last automatic check failed. Moon will try again.",
  rejected: "Moon restored the previous version after a failed update.",
  interrupted: "The last installation was interrupted. Moon will try again.",
  unknown: "No update result is available.",
};
let installation: UpdateStatus | null | undefined;
let readingUpdate: Promise<void> | undefined;
type UpdateAction = "check" | "install";
let updateAction: UpdateAction | undefined;
let updateRefresh: ReturnType<typeof setTimeout> | undefined;
let updateReadError = "";
let updateError: { action: UpdateAction; message: string } | undefined;
let lastCheck: { result: string; at: Date } | undefined;
const localTime = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeStyle: "short",
});

async function refreshInstallation(): Promise<void> {
  try {
    const next = await request<UpdateStatus | null>("update-status");
    if (
      next?.version !== installation?.version ||
      next?.state === "installing" ||
      installation?.state === "installing"
    ) {
      lastCheck = undefined;
      updateError = undefined;
    }
    installation = next;
    updateReadError = "";
  } catch (error) {
    installation = undefined;
    updateReadError = error instanceof Error ? error.message : String(error);
  }
}
async function readUpdateStatus(): Promise<void> {
  if (readingUpdate || updateAction) return;
  readingUpdate = refreshInstallation();
  await readingUpdate;
  readingUpdate = undefined;
  paintUpdate();
}
function offeredUpdate(): string | undefined {
  const result = lastCheck?.result;
  if (
    result &&
    /^\d{4}\.\d{2}\.\d{2}-\d{1,5}$/.test(result) &&
    installation &&
    result !== installation.version &&
    installation.state !== "installing"
  )
    return result;
  return undefined;
}
async function runUpdate(action: UpdateAction): Promise<void> {
  // A foreground click can arrive during a focus or timer refresh.
  // Recheck eligibility with fresh local state instead of losing the click.
  if (readingUpdate) await readingUpdate;
  if (
    updateAction ||
    !installation ||
    installation.state === "installing" ||
    (action === "install" && !offeredUpdate())
  )
    return;
  const previous = installation.version;
  updateAction = action;
  updateError = undefined;
  if (action === "check") lastCheck = undefined;
  paintUpdate();
  let result: string | undefined;
  try {
    result = await request<string>(`update-${action}`);
  } catch (error) {
    updateError = {
      action,
      message: error instanceof Error ? error.message : String(error),
    };
  } finally {
    await refreshInstallation();
    lastCheck = undefined;
    updateAction = undefined;
  }
  // A scheduled update can finish while the signed check is in flight.
  if (
    result &&
    installation &&
    !updateReadError &&
    (result === "installed"
      ? previous !== installation.version
      : previous === installation.version)
  ) {
    lastCheck = {
      result: result === installation.version ? "current" : result,
      at: new Date(),
    };
  }
  paintUpdate();
}
function paintUpdate(): void {
  clearTimeout(updateRefresh);
  const panel = content.querySelector<HTMLElement>(".update-summary");
  if (!panel) return;
  const check = panel.querySelector<HTMLButtonElement>(".check-update")!;
  const install = panel.querySelector<HTMLButtonElement>(".install-update")!;
  const title = panel.querySelector("h2")!;
  const detail = panel.querySelector<HTMLElement>(".description")!;
  const automatic = content.querySelector<HTMLElement>(".automatic-updates")!;
  const { result, at } = lastCheck ?? {};
  const available = offeredUpdate();
  const installing =
    updateAction === "install" || installation?.state === "installing";
  const busy = installing || updateAction === "check";
  let headline = "Moon " + (installation?.version ?? loaded.version);
  let message = "Check for a newer signed release without installing it.";
  if (installing) {
    headline = available ? `Updating to Moon ${available}…` : "Updating Moon…";
    message =
      "You can keep working. Your open windows and Settings draft will stay in place.";
  } else if (updateAction === "check") {
    headline = "Checking for updates…";
    message = "Moon is verifying the latest release from GitHub.";
  } else if (!installation) {
    if (readingUpdate) message = "Reading update status…";
    else if (updateReadError) message = updateReadError;
    else
      message =
        "Automatic updates are unavailable for this copy. Use the latest release to install Moon.";
  } else if (updateError) {
    headline =
      updateError.action === "install"
        ? "Update didn’t finish"
        : "Update check failed";
    message = updateError.message;
  } else if (result === "installed") {
    headline = `Moon ${installation.version} is installed`;
    message = "Your workspaces and open windows are preserved.";
  } else if (result && at) {
    headline =
      result === "current"
        ? "Moon is up to date"
        : result === "held"
          ? "No eligible update"
          : `Moon ${result} is available`;
    message = `Checked ${localTime.format(at)}`;
    if (result === "held")
      message += " · Moon skipped a release it already tried.";
  }
  if (title.textContent !== headline) title.textContent = headline;
  if (detail.textContent !== message) detail.textContent = message;
  panel.classList.toggle("checking", busy);
  const restoreFocus = !available && document.activeElement === install;
  check.hidden = installation === null || (!installation && !updateReadError);
  check.textContent = updateReadError ? "Retry status" : "Check for updates";
  check.classList.toggle("primary", !available);
  check.setAttribute("aria-disabled", String(busy));
  install.hidden = !available;
  install.textContent = installing ? "Updating…" : "Update now";
  install.setAttribute("aria-disabled", String(busy));
  if (restoreFocus && !check.hidden) check.focus({ preventScroll: true });
  automatic.hidden = !installation;
  if (!installation) return;
  const { version, machine, architecture, state, next_ms } = installation;
  const edition = machine ? "All users" : "Current user";
  const versionRow = infoRow(
    "Installed version",
    `${edition} · ${architecture} · Stable`,
    el("span", "version", version),
  );
  if (version !== loaded.version)
    versionRow
      .querySelector(".copy")!
      .append(
        el(
          "div",
          "description",
          `This Settings window is still on ${loaded.version}. Save any changes and reopen Settings to use the installed version.`,
        ),
      );
  automatic.replaceChildren(
    versionRow,
    infoRow("Update status", updateStates[state]),
  );
  const transitioning = ["installing", "pending", "finishing"].includes(state);
  if (next_ms && !transitioning) {
    automatic.append(
      infoRow(
        "Next check",
        next_ms > Date.now()
          ? `${state === "current" ? "Around" : "After"} ${localTime.format(next_ms)}`
          : "Due the next time Moon’s updater runs.",
      ),
    );
  }
  // Read only local state while an automatic install can supersede the
  // offer. Never start a network check on a timer or after navigating away.
  if ((transitioning || available) && !readingUpdate && !updateAction) {
    updateRefresh = setTimeout(() => {
      if (panel.isConnected && !document.hidden) void readUpdateStatus();
    }, 5000);
  }
}
function renderUpdate(): void {
  const check = button(
    "Check for updates",
    () => (updateReadError ? readUpdateStatus() : runUpdate("check")),
    "check-update primary",
  );
  const install = button(
    "Update now",
    () => runUpdate("install"),
    "install-update primary",
  );
  const actions = el("div", "actions update-actions");
  // Keep Check in place so a second click doesn't start an installation.
  actions.append(install, check);
  const panel = el("div", "row info-row card update-summary");
  const summary = el("div", "copy");
  summary.setAttribute("role", "status");
  summary.append(
    el("h2", "", "Moon"),
    el("div", "description", "Reading update status…"),
  );
  panel.append(icon("Update"), summary, actions);
  content.append(panel);
  const automatic = section("Automatic updates");
  automatic.classList.add("automatic-updates");
  automatic.after(
    el(
      "p",
      "note update-note",
      "Moon checks for updates about every 30 minutes. It installs verified releases in the background and switches versions when your desktop is idle.",
    ),
  );
  const release = button("View release", () => request("open-releases"));
  release.append(icon("external"));
  section("Release notes & downloads").append(
    infoRow(
      "Latest release on GitHub",
      "Read what changed or download an installer for your edition.",
      release,
      "book",
    ),
  );
  paintUpdate();
  void readUpdateStatus();
}
function renderAbout(): void {
  const brand = el("div", "about-brand card");
  const copy = el("div", "copy");
  copy.append(
    el("strong", "", "moon"),
    el("p", "", `Version ${loaded.version} · Windows 11`),
  );
  const updates = button("View updates", () => switchPage("Update"));
  updates.append(icon("arrow"));
  brand.append(mark(), copy, updates);
  content.append(brand);
  section("Desktop").classList.add("desktop-health");
  paintHealth();

  const config = section("Configuration");
  const file = infoRow(
    "Settings file",
    loaded.path,
    button("Open file", () => request("open-config")),
    "file",
  );
  file.querySelector(".description")!.classList.add("path");
  config.append(
    file,
    infoRow(
      "Configuration reference",
      "View all settings and their default values.",
      button("Open reference", () => request("open-reference")),
      "book",
    ),
  );

  const recovery = section("Recovery");
  recovery.append(
    infoRow(
      "Restore windows and stop Moon",
      "Use the tray menu, or press this shortcut when enabled.",
      el("kbd", "", "Ctrl + Alt + Shift + F12"),
      "Shortcuts",
    ),
  );
  content.append(
    el(
      "p",
      "note",
      "Settings stay on this PC. Closing Settings leaves Moon running.",
    ),
  );
}

const searchIndex: [
  page: string,
  title: string,
  terms: string,
  section?: string,
][] = [
  [
    "Overview",
    "Find and arrange windows",
    "apps titles search window move floating undo redo layout pin pinned unpin scratchpad stash hide release",
  ],
  [
    "Workspaces",
    "Saved setups",
    "profiles desk laptop presentation import export",
  ],
  [
    "Workspaces",
    "Apps on switch",
    "workspace capture tiled apps launch executable paths open apps automatically",
    "Workspace 1",
  ],
  [
    "Appearance",
    "Theme gallery",
    "presets linen slate forest import export palettes",
  ],
  [
    "General",
    "Workspace motion",
    "workspace carousel canvas animation sliding motion",
    "Focus & movement",
  ],
  [
    "General",
    "Focus & movement",
    "cursor pointer focus follows keyboard drag tile swap split title bar",
  ],
  [
    "General",
    "Window spacing",
    "gaps inner outer spacing single window tile maximum width ultrawide",
    "Space between windows",
  ],
  ["General", "Gaming", "game mode fullscreen detect pass every key"],
  ["About", "Desktop", "pause resume reload desktop health running status"],
  ["About", "Recovery", "emergency restore stop"],
  ["Appearance", "Theme", "light dark system colors", "Desktop theme"],
  [
    "Appearance",
    "Desktop bar",
    "height size opacity material backdrop mica acrylic workspace previews hover",
  ],
  ["Appearance", "Window borders", "width radius gradient focused color"],
  [
    "Workspaces",
    "Workspaces",
    "name icon monitor order desktop",
    "Workspace 1",
  ],
  [
    "Shortcuts",
    "Keyboard shortcuts",
    "keys bindings commands hotkey balance splits width height thirds half focus next previous cycle pin scratchpad stash hide release overlay screen recordings helper guide",
    "Available now",
  ],
  [
    "Rules",
    "App rules",
    "process class title match regex floating workspace ignore game gaming fullscreen passthrough enabled disable turn off",
  ],
  [
    "General",
    "Launch on sign-in",
    "startup login automatic launch start",
    "Startup",
  ],
  ["Bar", "Bar items", "widgets clock format align actions order"],
  ["Advanced", "Bar text & colors", "font palette foreground background"],
  [
    "Bar",
    "Weather",
    "city town current latitude longitude location forecast interval",
    "Weather location",
  ],
  [
    "Advanced",
    "Structured settings",
    "monitors widgets modes aliases lifecycle hooks startup shutdown reload",
  ],
  [
    "Update",
    "Updates & release notes",
    "automatic version check for updates downloads install upgrade",
  ],
  ["About", "About Moon", "version configuration file help reference"],
];
function renderPage(): void {
  if (!content) return;
  finishWindowDrag();
  clearPreviews();
  updateFooterVisibility();
  content.replaceChildren();
  nextField = 0;
  nav.querySelectorAll("button").forEach((b) => {
    if (b.dataset.page === active && !search)
      b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  });
  const heading = el("h1", "", search ? "Search settings" : active);
  heading.tabIndex = -1;
  const header = el("div", "page-heading");
  header.append(heading);
  content.append(header);
  const lead = search ? `Results for “${search}”` : descriptions[active];
  if (lead) content.append(el("p", "lead", lead));
  errorBox = el("div", "notice error", errorMessage);
  errorBox.setAttribute("role", "alert");
  errorBox.tabIndex = -1;
  errorBox.hidden = !errorMessage;
  content.append(errorBox);
  renderApplicationState();
  if (search) {
    const card = el("div", "card");
    const query = search.trim().toLowerCase();
    const terms = query.split(/\s+/);
    const rank = ([page, title]: (typeof searchIndex)[number]) =>
      Number(`${page} ${title}`.toLowerCase().includes(query));
    const matches = searchIndex
      .filter((entry) =>
        terms.every((term) => entry.join(" ").toLowerCase().includes(term)),
      )
      .sort((a, b) => rank(b) - rank(a));
    matches.forEach(([page, title, , section = title]) => {
      const hit = button(
        "",
        () => {
          switchPage(page);
          const target = pageSections().find(
            (item) => item.textContent === section,
          );
          if (target) focusSection(target);
        },
        "search-hit",
      );
      hit.append(
        icon(page),
        el("strong", "", title),
        el("span", "", page),
        icon("arrow"),
      );
      card.append(hit);
    });
    if (!matches.length)
      card.append(
        el(
          "div",
          "empty",
          "No settings found. Try “border”, “shortcut”, or “workspace”.",
        ),
      );
    content.append(card);
    return;
  }
  ({
    Overview: renderDesktop,
    General: renderGeneral,
    Appearance: renderAppearance,
    Bar: renderBar,
    Workspaces: renderWorkspaces,
    Shortcuts: renderShortcuts,
    Rules: renderRules,
    Advanced: renderAdvanced,
    Update: renderUpdate,
    About: renderAbout,
  })[active]!();
  sectionPicker();
}
let readySent = false;
async function boot(): Promise<void> {
  const help =
    active === "Shortcuts"
      ? refreshShortcuts()
      : active === "Overview"
        ? refreshDesktop()
        : Promise.resolve();
  try {
    loaded = await request<Loaded>("load");
    await help;
    settingsAvailable = true;
    draft = clone(loaded.snapshot.config);
    edits = [];
    undoDraft = undefined;
    renderShell();
    if (standaloneOverview && active === "Overview") focusOverview();
  } catch (e) {
    settingsAvailable = false;
    await help;
    if (active === "Overview") {
      renderDesktopOnly(e);
    } else if (active === "Shortcuts") {
      renderHelpOnly(e);
    } else {
      root.replaceChildren();
      const page = el("div", "page");
      page.append(
        mark(),
        el("h1", "", "Let’s get Settings ready"),
        el("p", "lead", e instanceof Error ? e.message : String(e)),
      );
      const actions = el("div", "actions");
      actions.append(
        button("Try again", boot, "primary"),
        button("Show current shortcuts", () => {
          active = "Shortcuts";
          void boot();
        }),
        button("Open configuration", () => request("open-config")),
      );
      page.append(actions);
      root.append(page);
    }
  }
  if (!readySent) {
    readySent = true;
    window.ipc?.postMessage(JSON.stringify({ id: 0, method: "ready" }));
  }
}
function refreshVisibleHelp(): void {
  if (active === "General" && settingsAvailable) void refreshStartup();
  if (!readySent || search) return;
  if (active === "Update") void readUpdateStatus();
  if (active === "About" && !desktopBusy) void refreshStatus().catch(showError);
  // Refresh a visible placement preview on activation. Action search
  // checks the original snapshot separately when the user picks a result.
  if (
    active === "Overview" &&
    desktopPanel?.isConnected &&
    (!confirmationOpen ||
      document.querySelector("dialog div:not([hidden]) > .tile-editor[open]"))
  )
    void refreshDesktop();
  if (active === "Shortcuts" && shortcutPanel?.isConnected)
    void refreshShortcuts();
  if (active === "General" && overviewPanel?.isConnected)
    void refreshOverview();
}
window.moonActivated = refreshVisibleHelp;
window.moonPreviewChanged = schedulePreviews;
window.addEventListener("focus", refreshVisibleHelp);
document.addEventListener("keydown", (event) => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
    event.preventDefault();
    if (confirmationOpen) return;
    void save();
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
    event.preventDefault();
    if (confirmationOpen) return;
    document
      .querySelector<HTMLInputElement>(
        !search && active === "Overview"
          ? "#window-search"
          : active === "Shortcuts" && !search
            ? "#shortcut-search"
            : "#search",
      )
      ?.focus();
  }
});
window.addEventListener("resize", schedulePreviews);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    finishWindowDrag();
    clearPreviews();
  } else {
    schedulePreviews();
    if (active === "Update" && !search) void readUpdateStatus();
  }
});
void boot();
