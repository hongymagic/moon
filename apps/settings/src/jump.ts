export type JumpTarget = {
  row: HTMLElement;
  tile?: HTMLElement;
  choose: () => void;
};

const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";

// Use one length for the whole set so a complete label is never a prefix.
function labelFor(index: number, count: number): string {
  const last = letters[index % letters.length]!;
  return count <= letters.length
    ? last
    : letters[Math.floor(index / letters.length)]! + last;
}

export function jumpButton(
  targets: JumpTarget[],
  hint: HTMLElement,
  change: (active: boolean) => void,
): HTMLButtonElement {
  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.className = "window-jump";
  trigger.textContent = "Jump";
  trigger.setAttribute("aria-pressed", "false");
  hint.setAttribute("aria-live", "polite");
  hint.hidden = true;
  trigger.disabled = !targets.length;
  if (targets.length > letters.length ** 2) {
    trigger.disabled = true;
    hint.hidden = false;
    hint.textContent =
      "Too many windows for letter labels. Narrow the list or select a window directly.";
    return trigger;
  }

  let prefix = "";
  const choices = new Map<string, JumpTarget>();
  const clear: (() => void)[] = [];
  function finish(): void {
    if (!choices.size) return;
    for (const undo of clear) undo();
    clear.length = 0;
    choices.clear();
    prefix = "";
    hint.hidden = true;
    hint.textContent = "";
    trigger.setAttribute("aria-pressed", "false");
    change(false);
  }
  function showPrefix(): void {
    hint.textContent = prefix
      ? prefix + " · Type the second letter or press Backspace to start over."
      : "Type a window label. Escape cancels.";
    for (const [label, { row, tile }] of choices) {
      for (const node of [row, tile])
        if (node)
          node.classList.toggle("jump-other", !label.startsWith(prefix));
    }
  }
  trigger.addEventListener("click", () => {
    if (choices.size) return finish();
    trigger.focus();
    change(true);
    trigger.setAttribute("aria-pressed", "true");
    targets.forEach((target, i) => {
      const label = labelFor(i, targets.length);
      choices.set(label, target);
      for (const node of [target.row, target.tile]) {
        if (!node) continue;
        const original = node.getAttribute("aria-label");
        const key = document.createElement("kbd");
        key.className = "jump-key";
        key.textContent = label;
        node.prepend(key);
        if (original) node.setAttribute("aria-label", original + " · " + label);
        clear.push(() => {
          key.remove();
          if (original) node.setAttribute("aria-label", original);
          node.classList.remove("jump-other");
        });
      }
    });
    hint.hidden = false;
    showPrefix();
  });
  trigger.addEventListener("blur", finish);
  trigger.addEventListener("keydown", (event) => {
    if (
      !choices.size ||
      event.isComposing ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey
    )
      return;
    const key = event.key;
    if (key !== "Escape" && key !== "Backspace" && !/^[A-Za-z]$/.test(key))
      return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    if (key === "Escape") return finish();
    prefix = key === "Backspace" ? "" : prefix + key.toUpperCase();
    const target = choices.get(prefix);
    if (target) {
      finish();
      target.choose();
    } else if (
      Array.from(choices.keys()).some((label) => label.startsWith(prefix))
    ) {
      showPrefix();
    } else {
      prefix = "";
      showPrefix();
      hint.textContent = "No such label. Try again or press Escape.";
    }
  });
  return trigger;
}
