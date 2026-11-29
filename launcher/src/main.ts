import "./styles.css";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";

// What the main button offers: to choose the game's executable, or to play
// (and, while the game runs, to close it).
type LauncherState = "checking" | "no-path" | "ready" | "launching" | "running" | "error";

function requireElement<T extends HTMLElement>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) {
    throw new Error(`Required launcher element ${selector} is missing.`);
  }
  return element;
}

const pathButton = requireElement<HTMLButtonElement>("#install-button");
const pathLabel = requireElement<HTMLSpanElement>("#install-label");
const playButton = requireElement<HTMLButtonElement>("#play-button");
const statusLine = requireElement<HTMLParagraphElement>("#install-status");
const errorMessage = requireElement<HTMLParagraphElement>("#error-message");
const titlebar = requireElement<HTMLDivElement>(".window-titlebar");
const minimizeButton = requireElement<HTMLButtonElement>("#minimize-button");
const maximizeButton = requireElement<HTMLButtonElement>("#maximize-button");
const closeButton = requireElement<HTMLButtonElement>("#close-button");
const launcher = requireElement<HTMLDivElement>(".launcher");
const sidebarToggle = requireElement<HTMLButtonElement>("#sidebar-toggle");
const libraryGame = requireElement<HTMLButtonElement>(".library-game");
const libraryEmpty = requireElement<HTMLParagraphElement>("#library-empty");
const gameContextMenu = requireElement<HTMLDivElement>("#game-context-menu");
const changePathMenuItem = requireElement<HTMLButtonElement>('[data-action="change-path"]');
const forgetPathMenuItem = requireElement<HTMLButtonElement>('[data-action="forget-path"]');
const openFolderMenuItem = requireElement<HTMLButtonElement>('[data-action="open-folder"]');
const appWindow = getCurrentWindow();
const SIDEBAR_COLLAPSED_KEY = "northstar.sidebar.collapsed";

let state: LauncherState = "checking";
let gamePath: string | null = null;

function updateSidebarCollapsed(collapsed: boolean): void {
  launcher.classList.toggle("is-sidebar-collapsed", collapsed);
  const label = collapsed ? "Expand sidebar" : "Collapse sidebar";
  sidebarToggle.setAttribute("aria-expanded", String(!collapsed));
  sidebarToggle.setAttribute("aria-label", label);
  sidebarToggle.title = label;
}

function setSidebarCollapsed(collapsed: boolean): void {
  updateSidebarCollapsed(collapsed);
  try {
    localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(collapsed));
  } catch (error: unknown) {
    showWindowError("Could not save the sidebar state", error);
  }
}

try {
  updateSidebarCollapsed(localStorage.getItem(SIDEBAR_COLLAPSED_KEY) === "true");
} catch (error: unknown) {
  updateSidebarCollapsed(false);
  showWindowError("Could not restore the sidebar state", error);
}

document.addEventListener("contextmenu", (event: MouseEvent) => {
  event.preventDefault();
});

function closeGameContextMenu(): void {
  gameContextMenu.hidden = true;
}

function updateGameContextMenuState(): void {
  const busy = state === "running" || state === "launching";
  changePathMenuItem.disabled = busy;
  forgetPathMenuItem.disabled = busy || gamePath === null;
  openFolderMenuItem.disabled = gamePath === null;
}

function showWindowError(action: string, error: unknown): void {
  errorMessage.hidden = false;
  errorMessage.textContent = `${action}: ${String(error)}`;
}

function setState(nextState: LauncherState, detail?: string): void {
  state = nextState;
  updateGameContextMenuState();
  errorMessage.hidden = nextState !== "error";
  errorMessage.textContent = nextState === "error" ? detail ?? "Something went wrong." : "";
  const hasPath = gamePath !== null;
  // No game yet: the page is the button and its line alone, and the
  // library says it is empty.
  document.querySelector(".game-page")?.classList.toggle("no-game", !hasPath);
  libraryGame.hidden = !hasPath;
  libraryEmpty.hidden = hasPath;
  // The game's settings only once there is a game; on their page when the
  // path goes, back to the games page.
  const settingsItem = document.querySelector<HTMLButtonElement>('.nav-item[data-view="settings"]');
  if (settingsItem) {
    settingsItem.hidden = !hasPath;
    if (!hasPath && settingsItem.classList.contains("is-active")) {
      showView("games");
    }
  }
  pathButton.hidden = hasPath && nextState !== "checking";
  pathButton.disabled = nextState === "checking";
  pathLabel.textContent = nextState === "checking" ? "CHECKING" : "SET GAME PATH";
  playButton.hidden = !hasPath || nextState === "checking";
  playButton.disabled = nextState === "launching";
  playButton.textContent = nextState === "running" ? "CLOSE" : nextState === "launching" ? "STARTING" : "PLAY";

  if (nextState === "checking") {
    statusLine.textContent = "Checking the game path…";
  } else if (nextState === "no-path") {
    statusLine.textContent = "Choose the game's executable to play.";
  } else if (nextState === "ready") {
    statusLine.textContent = gamePath ?? "";
  } else if (nextState === "launching") {
    statusLine.textContent = "Starting the game…";
  } else if (nextState === "running") {
    statusLine.textContent = detail ? `Running · log: ${detail}` : "The game is running";
  } else if (nextState === "error") {
    statusLine.textContent = gamePath ?? "The requested action could not be completed.";
  }
}

// The game's own pictures, read from the folder of the chosen game: its
// splash on the card, its logo as the title. None ship
// with the launcher; without a game path the page is plain.
async function showGameArt(): Promise<void> {
  const art = async (which: string): Promise<string | null> =>
    invoke<string | null>("game_image", { which }).catch(() => null);
  const [splash, logo, icon, name] = await Promise.all([
    art("splash"),
    art("logo"),
    art("icon"),
    invoke<string | null>("game_name").catch(() => null),
  ]);
  // The game's name, as its own config gives it.
  const shown = name ?? "Your game";
  for (const id of ["#library-game-name", "#game-title-text"]) {
    const element = document.querySelector<HTMLElement>(id);
    if (element) {
      element.textContent = shown;
    }
  }
  document.querySelector<HTMLImageElement>("#game-logo-art")?.setAttribute("alt", shown);
  const show = (id: string, url: string | null): void => {
    const image = document.querySelector<HTMLImageElement>(id);
    if (!image) {
      return;
    }
    if (url) {
      image.src = url;
    } else {
      image.removeAttribute("src");
    }
    image.hidden = url === null;
  };
  show("#game-logo-art", logo);
  show("#game-icon-art", icon);
  show("#feature-art", splash);
}

async function refresh(): Promise<void> {
  setState("checking");
  try {
    gamePath = await invoke<string | null>("get_game_path");
    void showGameArt();
    if (gamePath === null) {
      setState("no-path");
      return;
    }
    const running = await invoke<boolean>("get_game_running");
    setState(running ? "running" : "ready");
  } catch (error: unknown) {
    setState("error", `Could not check the game path: ${String(error)}`);
  }
}

// Asks for the game's executable and keeps the answer.
async function choosePath(): Promise<void> {
  try {
    const chosen = await open({
      title: "Choose the game's executable",
      multiple: false,
      directory: false,
      filters: [
        { name: "Executable", extensions: ["exe"] },
        { name: "All files", extensions: ["*"] },
      ],
    });
    if (typeof chosen !== "string") {
      return;
    }
    gamePath = await invoke<string>("set_game_path", { path: chosen });
    void showGameArt();
    setState("ready");
  } catch (error: unknown) {
    setState("error", `Could not set the game path: ${String(error)}`);
  }
}

libraryGame.addEventListener("contextmenu", (event: MouseEvent) => {
  event.preventDefault();
  event.stopPropagation();

  const menuWidth = 190;
  const menuHeight = 138;
  const left = Math.min(event.clientX, window.innerWidth - menuWidth - 8);
  const top = Math.min(event.clientY, window.innerHeight - menuHeight - 8);

  gameContextMenu.style.left = `${Math.max(8, left)}px`;
  gameContextMenu.style.top = `${Math.max(8, top)}px`;
  updateGameContextMenuState();
  gameContextMenu.hidden = false;
  gameContextMenu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
});

document.addEventListener("pointerdown", (event: PointerEvent) => {
  if (event.target instanceof Element && !gameContextMenu.contains(event.target)) {
    closeGameContextMenu();
  }
});

document.addEventListener("keydown", (event: KeyboardEvent) => {
  if (event.key === "Escape") {
    closeGameContextMenu();
  }
  // F11: the whole screen, and back.
  if (event.key === "F11") {
    event.preventDefault();
    void appWindow
      .isFullscreen()
      .then((fullscreen) => appWindow.setFullscreen(!fullscreen))
      .catch((error: unknown) => showWindowError("Could not change to full screen", error));
  }
  if (event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) {
    event.preventDefault();
  }
});

gameContextMenu.addEventListener("click", (event: MouseEvent) => {
  const target = event.target;
  if (!(target instanceof HTMLButtonElement)) {
    return;
  }
  const action = target.dataset.action;
  closeGameContextMenu();

  if (action === "change-path") {
    void choosePath();
  } else if (action === "forget-path") {
    void invoke("forget_game_path")
      .then(() => refresh())
      .catch((error: unknown) => showWindowError("Could not forget the game path", error));
  } else if (action === "open-folder") {
    void invoke("open_game_folder")
      .catch((error: unknown) => showWindowError("Could not open the game folder", error));
  } else if (action === "open-tavern") {
    void invoke("open_tavern")
      .catch((error: unknown) => showWindowError("Could not open Tavern", error));
  }
});

async function updateMaximizeState(): Promise<void> {
  try {
    const maximized = await appWindow.isMaximized();
    maximizeButton.classList.toggle("is-maximized", maximized);
    maximizeButton.setAttribute("aria-label", maximized ? "Restore window" : "Maximize window");
  } catch (error: unknown) {
    showWindowError("Could not check the window state", error);
  }
}

titlebar.addEventListener("pointerdown", (event: PointerEvent) => {
  if (event.button !== 0 || (event.target instanceof Element && event.target.closest("button"))) {
    return;
  }

  void appWindow.startDragging().catch((error: unknown) => {
    showWindowError("Could not move the window", error);
  });
});

minimizeButton.addEventListener("click", () => {
  void appWindow.minimize().catch((error: unknown) => {
    showWindowError("Could not minimize the window", error);
  });
});

maximizeButton.addEventListener("click", async () => {
  try {
    await appWindow.toggleMaximize();
    await updateMaximizeState();
  } catch (error: unknown) {
    showWindowError("Could not resize the window", error);
  }
});

closeButton.addEventListener("click", () => {
  void appWindow.close().catch((error: unknown) => {
    showWindowError("Could not close the window", error);
  });
});

sidebarToggle.addEventListener("click", () => {
  const collapsed = launcher.classList.toggle("is-sidebar-collapsed");
  setSidebarCollapsed(collapsed);
});

void updateMaximizeState();
void appWindow
  .onResized(() => {
    void updateMaximizeState();
  })
  .catch((error: unknown) => {
    showWindowError("Could not track the window state", error);
  });

pathButton.addEventListener("click", () => {
  void choosePath();
});

playButton.addEventListener("click", async () => {
  if (state === "running") {
    try {
      await invoke("close_game");
      setState("ready");
    } catch (error: unknown) {
      setState("error", `Could not close the game: ${String(error)}`);
    }
    return;
  }

  setState("launching");
  try {
    const log = await invoke<string>("play_game");
    setState("running", log);
  } catch (error: unknown) {
    setState("error", `Could not start the game: ${String(error)}`);
  }
});

void refresh();

// The game may end on its own: the button follows.
async function refreshGameProcess(): Promise<void> {
  if (state !== "running") {
    return;
  }
  await invoke<boolean>("get_game_running")
    .then((running) => {
      if (!running) {
        setState("ready");
      }
    })
    .catch(() => undefined);
}

window.setInterval(() => {
  void refreshGameProcess();
}, 1000);

// The views the top navigation switches between.
// (Looked up at each call: `setState` may switch views before this part
// of the script has run.)
function showView(view: string): void {
  const navItems = Array.from(document.querySelectorAll<HTMLButtonElement>(".nav-item"));
  const pages = Array.from(document.querySelectorAll<HTMLElement>("[data-page]"));
  for (const item of navItems) {
    const active = item.dataset.view === view;
    item.classList.toggle("is-active", active);
    if (active) {
      item.setAttribute("aria-current", "page");
    } else {
      item.removeAttribute("aria-current");
    }
  }
  for (const page of pages) {
    page.hidden = page.dataset.page !== view;
  }
}

for (const item of document.querySelectorAll<HTMLButtonElement>(".nav-item")) {
  item.addEventListener("click", () => showView(item.dataset.view ?? "games"));
}
libraryGame.addEventListener("click", () => showView("games"));

// The game's settings: kept by the native side, applied at the next start.
type GameSettings = {
  console: string;
  output: string;
  ports: boolean;
  waterRays: boolean;
  rayTracing: boolean;
  extraCompute: boolean;
  memorySaver: boolean;
};

const settingsForm = requireElement<HTMLFormElement>("#settings-form");
const settingsStatus = requireElement<HTMLParagraphElement>("#settings-status");

function field<T extends HTMLElement>(name: string): T {
  const element = settingsForm.elements.namedItem(name);
  if (!(element instanceof HTMLElement)) {
    throw new Error(`Setting ${name} is missing.`);
  }
  return element as T;
}

function fillSettings(settings: GameSettings): void {
  field<HTMLSelectElement>("console").value = settings.console;
  field<HTMLSelectElement>("output").value = settings.output;
  field<HTMLInputElement>("ports").checked = settings.ports;
  field<HTMLInputElement>("waterRays").checked = settings.waterRays;
  field<HTMLInputElement>("rayTracing").checked = settings.rayTracing;
  field<HTMLInputElement>("extraCompute").checked = settings.extraCompute;
  field<HTMLInputElement>("memorySaver").checked = settings.memorySaver;
}

function readSettings(): GameSettings {
  return {
    console: field<HTMLSelectElement>("console").value,
    output: field<HTMLSelectElement>("output").value,
    ports: field<HTMLInputElement>("ports").checked,
    waterRays: field<HTMLInputElement>("waterRays").checked,
    rayTracing: field<HTMLInputElement>("rayTracing").checked,
    extraCompute: field<HTMLInputElement>("extraCompute").checked,
    memorySaver: field<HTMLInputElement>("memorySaver").checked,
  };
}

settingsForm.addEventListener("submit", (event: SubmitEvent) => event.preventDefault());
settingsForm.addEventListener("change", () => {
  void invoke("set_settings", { settings: readSettings() })
    .then(() => {
      settingsStatus.textContent = "Saved.";
    })
    .catch((error: unknown) => {
      settingsStatus.textContent = `Could not save the settings: ${String(error)}`;
    });
});

void invoke<GameSettings>("get_settings")
  .then(fillSettings)
  .catch((error: unknown) => {
    settingsStatus.textContent = `Could not read the settings: ${String(error)}`;
  });
