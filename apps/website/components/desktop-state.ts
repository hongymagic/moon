export const workspaceNumbers = [1, 2, 3, 4] as const;

export type WorkspaceNumber = (typeof workspaceNumbers)[number];
export type Tile = 0 | 1;
type Direction = "left" | "right" | "up" | "down";
export type DropZone = "center" | Direction;

type Arrangement = {
  stacked: boolean;
  swapped: boolean;
};

export type Workspace = Arrangement & {
  secondOpen: boolean;
  focused: Tile;
  undo?: Arrangement;
  floating: [boolean, boolean];
  guideOnRight: boolean;
};

export type Desktop = {
  active: WorkspaceNumber;
  turn: number;
  spaces: Record<WorkspaceNumber, Workspace>;
};

export type DesktopAction =
  | { type: "reset" }
  | { type: "workspace"; workspace: WorkspaceNumber }
  | { type: "open-notes" | "move-guide" }
  | { type: "place"; tile: Tile; zone: DropZone }
  | { type: "undo" }
  | { type: "select"; tile: Tile }
  | { type: "focus" | "move"; direction: Direction }
  | { type: "float" };

function workspace(secondOpen: boolean): Workspace {
  return {
    secondOpen,
    focused: 0,
    swapped: false,
    stacked: false,
    floating: [false, false],
    guideOnRight: false,
  };
}

export const initialDesktop: Desktop = {
  active: 1,
  turn: 0,
  spaces: {
    1: workspace(false),
    2: workspace(true),
    3: workspace(true),
    4: { ...workspace(true), focused: 1 },
  },
};

export function otherTile(tile: Tile): Tile {
  return tile === 0 ? 1 : 0;
}

export function directionFromFocus(space: Workspace): Direction {
  const first = (space.focused === 0) !== space.swapped;
  if (space.stacked) return first ? "down" : "up";
  return first ? "right" : "left";
}

// The outer quarter of a target splits it. In a corner, use the nearest edge.
export function dropZone(x: number, y: number): DropZone | null {
  if (!(x >= 0 && x <= 1 && y >= 0 && y <= 1)) return null;
  const nearest = Math.min(x, 1 - x, y, 1 - y);
  if (nearest > 0.25) return "center";
  if (nearest === x) return "left";
  if (nearest === 1 - x) return "right";
  return nearest === y ? "up" : "down";
}

export function arrange(space: Workspace, tile: Tile, zone: DropZone): Arrangement {
  if (zone === "center") return { stacked: space.stacked, swapped: !space.swapped };
  return {
    stacked: zone === "up" || zone === "down",
    swapped: (tile === 0) !== (zone === "left" || zone === "up"),
  };
}

function place(space: Workspace, tile: Tile, zone: DropZone) {
  if (!space.secondOpen || space.floating.some(Boolean)) return space;
  const next = arrange(space, tile, zone);
  if (space.stacked === next.stacked && space.swapped === next.swapped) return space;
  const undo = { stacked: space.stacked, swapped: space.swapped };
  return { ...space, ...next, focused: tile, undo };
}

export function adjacentWorkspace(current: WorkspaceNumber, offset: -1 | 1): WorkspaceNumber {
  const count = workspaceNumbers.length;
  return workspaceNumbers[(current - 1 + offset + count) % count];
}

export function updateDesktop(desktop: Desktop, action: DesktopAction): Desktop {
  if (action.type === "reset") return initialDesktop;
  if (action.type === "workspace") {
    if (action.workspace === desktop.active) return desktop;

    const count = workspaceNumbers.length;
    const distance = action.workspace - desktop.active;
    const shortest =
      Math.abs(distance) > count / 2 ? distance - Math.sign(distance) * count : distance;

    return { ...desktop, active: action.workspace, turn: desktop.turn + shortest };
  }

  const space = desktop.spaces[desktop.active];
  const updated = updateWorkspace(space, action);
  if (updated === space) return desktop;

  return {
    ...desktop,
    spaces: { ...desktop.spaces, [desktop.active]: updated },
  };
}

function updateWorkspace(
  space: Workspace,
  action: Exclude<DesktopAction, { type: "workspace" | "reset" }>,
): Workspace {
  switch (action.type) {
    case "move-guide":
      return { ...space, guideOnRight: !space.guideOnRight };
    case "open-notes":
      return space.secondOpen
        ? {
            ...space,
            secondOpen: false,
            focused: 0,
            floating: [space.floating[0], false],
            undo: undefined,
          }
        : { ...space, secondOpen: true, focused: 1 };
    case "place":
      return place(space, action.tile, action.zone);
    case "undo":
      return space.undo ? { ...space, ...space.undo, undo: undefined } : space;
    case "select":
      return action.tile === 0 || space.secondOpen ? { ...space, focused: action.tile } : space;
    case "focus":
    case "move": {
      if (!space.secondOpen || action.direction !== directionFromFocus(space)) {
        return space;
      }
      if (action.type === "focus") {
        return { ...space, focused: otherTile(space.focused) };
      }
      return place(space, space.focused, "center");
    }
    case "float": {
      const floating: Workspace["floating"] = [...space.floating];
      floating[space.focused] = !floating[space.focused];
      return { ...space, floating, undo: undefined };
    }
  }
}

export function shortcutAction(
  event: Pick<KeyboardEvent, "altKey" | "ctrlKey" | "metaKey" | "shiftKey" | "code" | "key">,
): DesktopAction | undefined {
  if (!event.altKey || event.metaKey) return;
  if (event.ctrlKey) {
    return !event.shiftKey && event.code === "KeyZ" ? { type: "undo" } : undefined;
  }

  if (!event.shiftKey) {
    const number = workspaceNumbers.find(
      (workspace) => event.key === String(workspace) || event.code === "Digit" + workspace,
    );
    if (number) return { type: "workspace", workspace: number };
  }

  if (event.shiftKey && (event.code === "Space" || event.key === " ")) {
    return { type: "float" };
  }

  const arrows: Record<string, Direction> = {
    KeyH: "left",
    ArrowLeft: "left",
    KeyL: "right",
    ArrowRight: "right",
    KeyK: "up",
    ArrowUp: "up",
    KeyJ: "down",
    ArrowDown: "down",
  };
  const direction = arrows[event.code] ?? arrows[event.key];
  if (direction) return { type: event.shiftKey ? "move" : "focus", direction };
}
