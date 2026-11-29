import "./splash.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// The window shown while the game starts: the native side says how far
// along it is (`loading-progress`, a percentage) and closes the window when
// the game's first screen is there.
const percent = document.querySelector<HTMLSpanElement>("#splash-percent");

document.addEventListener("contextmenu", (event: MouseEvent) => event.preventDefault());

void listen<number>("loading-progress", (event) => {
  if (percent) {
    percent.textContent = `${Math.round(event.payload)}%`;
  }
});

// The game's own splash picture, from its folder (nothing of it ships with
// the launcher).
void invoke<string | null>("game_image", { which: "splash" })
  .then((url) => {
    const art = document.querySelector<HTMLImageElement>("#splash-art");
    if (art && url) {
      art.src = url;
      art.hidden = false;
    }
  })
  .catch(() => undefined);
