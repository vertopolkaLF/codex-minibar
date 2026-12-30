import { readFileSync } from "node:fs";
import path from "node:path";
import type { JsonObject } from "@elgato/utils";

import type { MetricSnapshot, ProviderSnapshot, SnapshotResponse, WindowSnapshot } from "./bridge";

export type ValueMode = "remaining" | "used";
export type Presentation =
  | "numbers"
  | "bars"
  | "rings"
  | "solid"
  | "progress_horizontal"
  | "progress_vertical"
  | "progress_rail"
  | "reset_time"
  | "reset_countdown";
export type WidgetKind = "single_limit" | "dual_limit";
export type ResetDisplay = "countdown" | "time" | "hidden";
export type ClickAction = "open_popup" | "open_provider" | "cycle_provider";
export type KeyFont = "inter" | "segoe" | "arial" | "consolas";
export type ProviderMark = "hidden" | "text" | "logo";

export interface ActionSettings extends JsonObject {
  /** Provider instance id; the primary instance keeps the driver id. */
  provider: string;
  widget: WidgetKind;
  singleMetricId: string;
  metricIds: string[];
  presentation: Presentation;
  resetDisplay: ResetDisplay;
  valueMode: ValueMode;
  showPercentSymbol: boolean;
  showPace: boolean;
  font: KeyFont;
  providerMark: ProviderMark;
  coloredProviderMark: boolean;
  showCountdown: boolean;
  clickAction: ClickAction;
  cycleProviders: string[];
  cycleIndex: number;
}

export const DEFAULT_SETTINGS: ActionSettings = {
  provider: "codex",
  widget: "single_limit",
  singleMetricId: "codex.session",
  metricIds: ["codex.session"],
  presentation: "rings",
  resetDisplay: "countdown",
  valueMode: "remaining",
  showPercentSymbol: true,
  showPace: true,
  font: "inter",
  providerMark: "hidden",
  coloredProviderMark: false,
  showCountdown: true,
  clickAction: "open_popup",
  cycleProviders: ["codex", "claude", "cursor"],
  cycleIndex: 0,
};

function normalizePresentation(value: unknown): Presentation {
  switch (value) {
    case "numbers":
    case "bars":
    case "rings":
    case "solid":
    case "progress_horizontal":
    case "progress_vertical":
    case "progress_rail":
    case "reset_time":
    case "reset_countdown":
      return value;
    default:
      return DEFAULT_SETTINGS.presentation;
  }
}

function normalizeWidget(value: unknown): WidgetKind {
  return value === "dual_limit" ? "dual_limit" : "single_limit";
}

function normalizeResetDisplay(value: unknown): ResetDisplay {
  switch (value) {
    case "time":
    case "hidden":
      return value;
    default:
      return "countdown";
  }
}

function normalizeFont(value: unknown): KeyFont {
  switch (value) {
    case "segoe":
    case "arial":
    case "consolas":
      return value;
    default:
      return "inter";
  }
}

function normalizeProviderMark(value: unknown, widget: WidgetKind): ProviderMark {
  if (value === "logo") return "logo";
  if (value === "text") return widget === "dual_limit" ? "logo" : "text";
  return "hidden";
}

// Stream Deck's SVG rasterizer treats font-family as a single family name, not a CSS stack.
const FONT_FAMILIES: Record<KeyFont, string> = {
  inter: "Inter",
  segoe: "Segoe UI",
  arial: "Arial",
  consolas: "Consolas",
};

function fontFamily(settings: ActionSettings): string {
  return FONT_FAMILIES[settings.font] ?? FONT_FAMILIES.inter;
}

type LogoShape =
  | {
      kind: "path";
      d: string;
      evenodd?: boolean;
      strokeWidth?: number;
      linecap?: "round";
      linejoin?: "round";
    }
  | {
      kind: "rect";
      x: number;
      y: number;
      width: number;
      height: number;
      rx?: number;
      strokeWidth: number;
    };

interface LogoGlyph {
  /** `[minX, minY, width, height]` matching the source SVG `viewBox`. */
  viewBox: readonly [number, number, number, number];
  shapes: readonly LogoShape[];
}

const PROVIDER_LOGOS: Record<string, LogoGlyph> = {
  codex: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        evenodd: true,
        d: "M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z",
      },
    ],
  },
  chatgpt: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M22.282 9.821a6 6 0 0 0-.516-4.91a6.05 6.05 0 0 0-6.51-2.9A6.065 6.065 0 0 0 4.981 4.18a6 6 0 0 0-3.998 2.9a6.05 6.05 0 0 0 .743 7.097a5.98 5.98 0 0 0 .51 4.911a6.05 6.05 0 0 0 6.515 2.9A6 6 0 0 0 13.26 24a6.06 6.06 0 0 0 5.772-4.206a6 6 0 0 0 3.997-2.9a6.06 6.06 0 0 0-.747-7.073M13.26 22.43a4.48 4.48 0 0 1-2.876-1.04l.141-.081l4.779-2.758a.8.8 0 0 0 .392-.681v-6.737l2.02 1.168a.07.07 0 0 1 .038.052v5.583a4.504 4.504 0 0 1-4.494 4.494M3.6 18.304a4.47 4.47 0 0 1-.535-3.014l.142.085l4.783 2.759a.77.77 0 0 0 .78 0l5.843-3.369v2.332a.08.08 0 0 1-.033.062L9.74 19.95a4.5 4.5 0 0 1-6.14-1.646M2.34 7.896a4.5 4.5 0 0 1 2.366-1.973V11.6a.77.77 0 0 0 .388.677l5.815 3.354l-2.02 1.168a.08.08 0 0 1-.071 0l-4.83-2.786A4.504 4.504 0 0 1 2.34 7.872zm16.597 3.855l-5.833-3.387L15.119 7.2a.08.08 0 0 1 .071 0l4.83 2.791a4.494 4.494 0 0 1-.676 8.105v-5.678a.79.79 0 0 0-.407-.667m2.01-3.023l-.141-.085l-4.774-2.782a.78.78 0 0 0-.785 0L9.409 9.23V6.897a.07.07 0 0 1 .028-.061l4.83-2.787a4.5 4.5 0 0 1 6.68 4.66zm-12.64 4.135l-2.02-1.164a.08.08 0 0 1-.038-.057V6.075a4.5 4.5 0 0 1 7.375-3.453l-.142.08L8.704 5.46a.8.8 0 0 0-.393.681z",
      },
    ],
  },
  claude: {
    viewBox: [0, 0, 256, 257],
    shapes: [
      {
        kind: "path",
        d: "m50.228 170.321l50.357-28.257l.843-2.463l-.843-1.361h-2.462l-8.426-.518l-28.775-.778l-24.952-1.037l-24.175-1.296l-6.092-1.297L0 125.796l.583-3.759l5.12-3.434l7.324.648l16.202 1.101l24.304 1.685l17.629 1.037l26.118 2.722h4.148l.583-1.685l-1.426-1.037l-1.101-1.037l-25.147-17.045l-27.22-18.017l-14.258-10.37l-7.713-5.25l-3.888-4.925l-1.685-10.758l7-7.713l9.397.649l2.398.648l9.527 7.323l20.35 15.75L94.817 91.9l3.889 3.24l1.555-1.102l.195-.777l-1.75-2.917l-14.453-26.118l-15.425-26.572l-6.87-11.018l-1.814-6.61c-.648-2.723-1.102-4.991-1.102-7.778l7.972-10.823L71.42 0l10.63 1.426l4.472 3.888l6.61 15.101l10.694 23.786l16.591 32.34l4.861 9.592l2.592 8.879l.973 2.722h1.685v-1.556l1.36-18.211l2.528-22.36l2.463-28.776l.843-8.1l4.018-9.722l7.971-5.25l6.222 2.981l5.12 7.324l-.713 4.73l-3.046 19.768l-5.962 30.98l-3.889 20.739h2.268l2.593-2.593l10.499-13.934l17.628-22.036l7.778-8.749l9.073-9.657l5.833-4.601h11.018l8.1 12.055l-3.628 12.443l-11.342 14.388l-9.398 12.184l-13.48 18.147l-8.426 14.518l.778 1.166l2.01-.194l30.46-6.481l16.462-2.982l19.637-3.37l8.88 4.148l.971 4.213l-3.5 8.62l-20.998 5.184l-24.628 4.926l-36.682 8.685l-.454.324l.519.648l16.526 1.555l7.065.389h17.304l32.21 2.398l8.426 5.574l5.055 6.805l-.843 5.184l-12.962 6.611l-17.498-4.148l-40.83-9.721l-14-3.5h-1.944v1.167l11.666 11.406l21.387 19.314l26.767 24.887l1.36 6.157l-3.434 4.86l-3.63-.518l-23.526-17.693l-9.073-7.972l-20.545-17.304h-1.36v1.814l4.73 6.935l25.017 37.59l1.296 11.536l-1.814 3.76l-6.481 2.268l-7.13-1.297l-14.647-20.544l-15.1-23.138l-12.185-20.739l-1.49.843l-7.194 77.448l-3.37 3.953l-7.778 2.981l-6.48-4.925l-3.436-7.972l3.435-15.749l4.148-20.544l3.37-16.333l3.046-20.285l1.815-6.74l-.13-.454l-1.49.194l-15.295 20.999l-23.267 31.433l-18.406 19.702l-4.407 1.75l-7.648-3.954l.713-7.064l4.277-6.286l25.47-32.405l15.36-20.092l9.917-11.6l-.065-1.686h-.583L44.07 198.125l-12.055 1.555l-5.185-4.86l.648-7.972l2.463-2.593l20.35-13.999z",
      },
    ],
  },
  cursor: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M11.503.131L1.891 5.678a.84.84 0 0 0-.42.726v11.188c0 .3.162.575.42.724l9.609 5.55a1 1 0 0 0 .998 0l9.61-5.55a.84.84 0 0 0 .42-.724V6.404a.84.84 0 0 0-.42-.726L12.497.131a1.01 1.01 0 0 0-.996 0M2.657 6.338h18.55c.263 0 .43.287.297.515L12.23 22.918c-.062.107-.229.064-.229-.06V12.335a.59.59 0 0 0-.295-.51l-9.11-5.257c-.109-.063-.064-.23.061-.23",
      },
    ],
  },
  opencode: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M22 24H2V0h20zM17 4.8H7v14.4h10z",
      },
    ],
  },
  openrouter: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M18.654 3.87a5.087 5.087 0 110 10.174L23.7 19.09c.64.641.187 1.737-.72 1.737H8.48a8.479 8.479 0 010-16.958h10.175zM8.479 7.26a5.087 5.087 0 100 10.176 5.087 5.087 0 000-10.175z",
      },
    ],
  },
  antigravity: {
    viewBox: [0, 0, 100, 100],
    shapes: [
      {
        kind: "path",
        d: "M85.2843 88.0301C90.1329 91.6664 97.4057 89.2422 90.7389 82.5755C70.7389 63.1816 74.9813 9.84827 50.1329 9.84827C25.2843 9.84827 29.5267 63.1816 9.52673 82.5755C2.25402 89.8483 10.1328 91.6664 14.9813 88.0301C33.7692 75.3028 32.5571 52.8786 50.1329 52.8786C67.7086 52.8786 66.4965 75.3028 85.2843 88.0301Z",
      },
    ],
  },
  grok: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815",
      },
    ],
  },
  kiro: {
    viewBox: [0, 0, 256, 312],
    shapes: [
      {
        kind: "path",
        evenodd: true,
        d: "M49.375 241.177c-32.186 71.33 36.35 89.215 86.9 47.471c14.854 46.813 70.609 11.894 90.603-24.37c44.07-79.928 26.273-161.466 21.705-178.285c-31.328-114.698-187.91-114.812-214.86.585c-6.294 20.194-6.404 43.162-9.969 67.009c-1.797 12.025-3.064 19.7-7.717 32.348c-2.676 7.272-6.357 13.73-12.14 24.612c-8.982 16.904-5.192 49.53 41.103 32.61v.012z M142.393 135.634c-12.853 0-14.772-15.359-14.772-24.515c0-8.264 1.48-14.83 4.286-18.993c2.467-3.663 5.996-5.52 10.486-5.52s8.342 1.887 11.06 5.61c3.095 4.243 4.73 10.778 4.73 18.903c0 15.352-5.902 24.515-15.788 24.515zm52.875 0c-12.854 0-14.774-15.359-14.774-24.515c0-8.264 1.482-14.83 4.287-18.993c2.467-3.663 5.996-5.52 10.487-5.52s8.34 1.887 11.058 5.61c3.096 4.243 4.733 10.778 4.733 18.903c0 15.352-5.903 24.515-15.79 24.515z",
      },
    ],
  },
  commandcode: {
    viewBox: [0, 0, 100, 100],
    shapes: [
      {
        kind: "path",
        strokeWidth: 9,
        linecap: "round",
        linejoin: "round",
        d: "M38 38H27C20.925 38 16 33.075 16 27C16 20.925 20.925 16 27 16C33.075 16 38 20.925 38 27V73C38 79.075 33.075 84 27 84C20.925 84 16 79.075 16 73C16 66.925 20.925 62 27 62H73C79.075 62 84 66.925 84 73C84 79.075 79.075 84 73 84C66.925 84 62 79.075 62 73V27C62 20.925 66.925 16 73 16C79.075 16 84 20.925 84 27C84 33.075 79.075 38 73 38H38V62",
      },
    ],
  },
  workbuddy: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "rect",
        x: 3.2,
        y: 3.2,
        width: 17.6,
        height: 17.6,
        rx: 5,
        strokeWidth: 1.6,
      },
      {
        kind: "path",
        strokeWidth: 1.8,
        linecap: "round",
        linejoin: "round",
        d: "M7.2 8.4l2.1 7.2 2.7-4.8 2.7 4.8 2.1-7.2",
      },
    ],
  },
  freebuff: {
    viewBox: [0, 12.74, 77.19, 77.19],
    shapes: [
      {
        kind: "path",
        d: "M0 31.07C0 25.57 0 22.4 0.71 19.73C1.61 16.33 3.59 14.35 6.98 13.45C9.66 12.74 12.83 12.74 18.33 12.74L67.53 12.74C70.43 12.74 72.1 12.74 73.5 13.12C75.29 13.59 76.33 14.63 76.8 16.42C77.18 17.82 77.18 19.49 77.18 22.39C77.18 25.28 77.18 26.95 76.8 28.36C76.33 30.15 75.29 31.19 73.5 31.66C72.1 32.04 70.43 32.04 67.53 32.04L22.67 32.04C20.81 32.04 19.3 33.55 19.3 35.41L19.3 80.28C19.3 83.18 19.3 84.85 18.92 86.25C18.45 88.04 17.4 89.08 15.62 89.55C14.21 89.93 12.54 89.93 9.65 89.93C6.75 89.93 5.08 89.93 3.68 89.55C1.89 89.08 0.85 88.04 0.38 86.25C0 84.85 0 83.18 0 80.28Z",
      },
      {
        kind: "path",
        d: "M25.08 50.37C25.08 46.61 25.08 44.44 25.58 42.6C26.18 40.29 27.54 38.93 29.86 38.32C31.69 37.83 33.86 37.83 37.63 37.83L54.03 37.83C56.92 37.83 58.59 37.83 60 38.2C61.78 38.68 62.82 39.72 63.3 41.5C63.67 42.91 63.67 44.58 63.67 47.48C63.67 50.37 63.67 52.04 63.3 53.45C62.82 55.23 61.78 56.28 60 56.75C58.59 57.12 56.92 57.12 54.03 57.12L47.76 57.12C45.89 57.12 44.38 58.64 44.38 60.5L44.38 80.28C44.38 83.18 44.38 84.85 44 86.25C43.53 88.04 42.49 89.08 40.7 89.55C39.29 89.93 37.63 89.93 34.73 89.93C31.84 89.93 30.17 89.93 28.76 89.55C26.97 89.08 25.93 88.04 25.46 86.25C25.08 84.85 25.08 83.18 25.08 80.28Z",
      },
    ],
  },
  muse: {
    viewBox: [0, 0, 256, 174],
    shapes: [
      {
        kind: "path",
        d: "M63.043 0c9.243 0 15.854 7.218 15.854 18.542c0 11.322-1.826 21.536-4.854 43.22c-2.172 15.192-5.895 38.387-7.448 48.031c2.982-5.702 9.969-19.029 11.208-21.531c14.635-29.536 29.887-55.921 34.282-62.907c5.829-9.328 10.955-13.063 18.885-13.063c4.119 0 9.02 2.08 11.448 4.854c3.293 3.765 3.98 9.834 3.865 16.448c-.172 10.146-1.488 26.324-3.292 44.355c-.803 8.028-2.352 24.414-3.396 35.407c9.369-16.761 26.707-47.59 33.699-58.355c6.094-9.384 12.221-15.427 20.458-15.428c7.107 0 15.866 5.023 15.344 18.376c-.767 19.708-3.61 62.633-4.906 81.897c8.718-12.69 20.165-31.472 24.459-38.532c4.34-7.14 8.794-12.909 15.552-13.105c6.935-.2 11.58 4.514 11.792 11.792c.21 7.28-4.128 15.467-9.886 24.761c-6.248 10.086-13.241 20.88-21.75 30.959c-8.508 10.077-16.328 17.74-28.26 17.74c-10.688 0-18.208-7.103-18.73-20.105c-.272-6.813 1.017-21.465 1.99-32.917c1.125-13.26 2.486-26.064 3.437-34.532c-9.394 17.202-29.166 53.221-38.063 67.282c-8.706 13.757-12.947 18.603-22.136 18.605c-9.191 0-13.224-6.62-13.354-16.584c-.147-10.806 7.97-75.694 10.719-97.313c-4.456 9.535-15.41 32.944-22.282 46.865c-6.647 13.47-17.795 36.747-25.885 50.157c-5.83 9.66-12.377 16.874-22.084 16.875c-9.708 0-15.188-6.526-15.188-17.021s3.039-27.98 6.303-49.668a1998 1998 0 0 1 5.593-34.052c1.539-8.776 4.211-24.216 5.854-33.698c-7.465 11.625-20.901 32.55-24.99 38.854c-4.545 7.012-8.625 12.124-15.385 12.125C4.436 88.334 0 82.512 0 75.751s3.439-11.973 9.02-21.146c7.17-11.788 20.056-27.856 27.116-36.292C44.456 8.37 52.772 0 63.043 0",
      },
    ],
  },
  copilot: {
    viewBox: [0, 0, 100, 100],
    shapes: [
      {
        kind: "path",
        d: "M79.7057 21.6044C85.0857 27.2967 87.3915 35.1429 88.3522 46.0659C90.8885 46.0659 93.2711 46.6428 94.8851 48.8352L97.8826 52.9121C98.728 54.0659 99.1892 55.4505 99.1892 56.9121V67.9505C99.1833 68.6605 99.0137 69.3596 98.6938 69.9934C98.3739 70.6271 97.9122 71.1784 97.3446 71.6044C83.7791 81.5275 67.0241 89.5275 50 89.5275C31.1698 89.5275 12.2627 78.6428 2.65542 71.6044C2.08785 71.1784 1.62614 70.6271 1.30621 69.9934C0.986278 69.3596 0.816752 68.6605 0.810822 67.9505L0.810822 56.9121C0.810822 55.4505 1.27197 54.0659 2.11741 52.8736L5.11488 48.8352C6.7289 46.6428 9.1115 46.0659 11.6478 46.0659C12.6085 35.1429 14.8759 27.2967 20.2944 21.6044C30.5165 10.7582 44.0819 9.52747 49.8463 9.52747H50C55.6491 9.52747 69.3683 10.6429 79.7057 21.6044ZM50 39.7967C48.8471 39.7967 47.5021 39.8736 46.0418 40.0275C45.678 41.7486 44.8848 43.3496 43.7361 44.6813C42.1163 46.2842 40.1962 47.5511 38.0858 48.4092C35.9755 49.2672 33.7165 49.6995 31.4388 49.6813C28.8256 49.6813 26.0971 49.1044 23.8683 47.6813C21.7547 48.4121 19.7179 49.4121 19.5642 51.9121C19.3721 56.6044 19.3336 61.3352 19.3336 66.0659C19.3336 68.4121 19.3336 70.7967 19.2568 73.1813C19.2568 74.5659 20.1022 75.8352 21.3704 76.4121C31.5156 81.0275 41.1613 83.3736 50 83.3736C58.8387 83.3736 68.446 81.0659 78.6297 76.4121C79.2511 76.1286 79.7794 75.6746 80.1535 75.1028C80.5276 74.531 80.7321 73.8647 80.7432 73.1813C80.8585 66.1044 80.7432 58.9505 80.4358 51.9121C80.2821 49.3736 78.2454 48.4121 76.1318 47.6813C73.9029 49.1044 71.136 49.6429 68.5612 49.6429C66.2861 49.6662 64.0288 49.2399 61.9186 48.3885C59.8084 47.5371 57.8868 46.2773 56.2639 44.6813C55.1153 43.3496 54.322 41.7486 53.9582 40.0275C52.6516 39.8736 51.3066 39.8352 50 39.7967ZM39.6242 56.7198C41.853 56.7198 43.6592 58.489 43.6592 60.7198V68.1044C43.6592 69.1653 43.2381 70.1827 42.4886 70.9328C41.7391 71.683 40.7226 72.1044 39.6626 72.1044C38.6026 72.1044 37.5861 71.683 36.8366 70.9328C36.087 70.1827 35.666 69.1653 35.666 68.1044V60.6813C35.666 58.4505 37.4337 56.6813 39.6626 56.6813L39.6242 56.7198ZM60.1453 56.7198C62.3742 56.7198 64.1419 58.489 64.1419 60.7198V68.1044C64.1419 69.1653 63.7208 70.1827 62.9713 70.9328C62.2218 71.683 61.2052 72.1044 60.1453 72.1044C59.0853 72.1044 58.0688 71.683 57.3192 70.9328C56.5697 70.1827 56.1487 69.1653 56.1487 68.1044V60.6813C56.1487 58.4505 57.9548 56.6813 60.1453 56.6813V56.7198ZM32.0921 20.4121C27.788 20.8352 24.1757 22.2582 22.3311 24.2582C18.3345 28.6044 19.1799 39.6813 21.4857 42.0275C23.7655 43.9275 26.6682 44.9142 29.6326 44.7967C32.2458 44.7967 37.1647 44.2198 41.1998 40.1044C43.0059 38.3736 44.0819 34.0659 43.9666 29.7198C43.8514 26.2198 42.8522 23.2967 41.3919 22.0659C39.7779 20.6813 36.1655 20.0659 32.0921 20.4121ZM58.6081 22.0659C57.1478 23.2967 56.1487 26.2198 56.0334 29.7198C55.9181 34.0659 56.9941 38.3736 58.8003 40.1044C60.3121 41.6165 62.111 42.8106 64.0909 43.6164C66.0708 44.4223 68.1918 44.8236 70.329 44.7967C73.7492 44.7967 76.8619 43.6813 78.5144 42.0275C80.8201 39.6813 81.6655 28.6044 77.6689 24.2198C75.8243 22.2967 72.212 20.8352 67.9079 20.4121C63.8345 20.0275 60.2221 20.6813 58.6081 22.0659ZM50 31.0659C49.0009 31.0659 47.848 31.1429 46.5414 31.2582C46.6951 31.9121 46.7335 32.6813 46.8104 33.4505C46.8104 34.0275 46.8104 34.6044 46.7335 35.1813C47.9633 35.0659 49.0393 35.0659 50 35.0659C50.9992 35.0659 52.0367 35.0659 53.2665 35.1813C53.1896 34.5659 53.1896 34.0275 53.1896 33.4505C53.2665 32.6813 53.3049 31.9121 53.4586 31.2582C52.152 31.1429 50.9992 31.0659 50 31.0659Z",
      },
    ],
  },
  zai: {
    viewBox: [0, 0, 100, 100],
    shapes: [
      {
        kind: "path",
        d: "M52.3767 10.0721L45.8028 19.4273C44.7914 20.8938 43.072 21.804 41.2516 21.804H5.34765V10.0215C5.29708 10.0721 52.3767 10.0721 52.3767 10.0721Z",
      },
      {
        kind: "path",
        d: "M97.0291 10.0722L40.5942 90.0216H2.97095L59.4058 10.0722H97.0291Z",
      },
      {
        kind: "path",
        d: "M47.6233 90.0215L54.2478 80.6157C55.2592 79.1492 56.9785 78.2389 58.799 78.2389H94.6524V90.0215H47.6233Z",
      },
    ],
  },
  kimi: {
    viewBox: [0, 0.56, 24, 24],
    shapes: [
      {
        kind: "path",
        evenodd: true,
        d: "M21.7202 0.939941C22.9502 0.939941 23.9502 1.93994 23.9502 3.16994C23.9502 4.39994 22.9502 5.39994 21.7202 5.39994H19.7502C19.6002 5.39994 19.4902 5.27994 19.4902 5.13994V3.16994C19.4902 1.93994 20.4902 0.939941 21.7202 0.939941ZM9.39 13.9501L17.82 5.59012C17.98 5.43012 17.89 5.12012 17.68 5.12012H13.14C13.14 5.12012 13.04 5.14012 13 5.18012L3.92 14.1901C3.78 14.3301 3.57 14.2101 3.57 13.9801V5.39012C3.57 5.24012 3.47 5.12012 3.35 5.12012H0.219999C0.0999993 5.12012 0 5.24012 0 5.39012V23.9201C0 24.0701 0.0999993 24.1901 0.219999 24.1901H3.35C3.47 24.1901 3.57 24.0701 3.57 23.9201V20.1401C3.57 20.0601 3.6 19.9801 3.65 19.9301L6.47 17.1401C6.54 17.0701 6.63 17.0601 6.71 17.1101L14.24 22.6501C15.47 23.4801 16.85 23.9901 18.25 24.1401C18.37 24.1501 18.48 24.0301 18.48 23.8701V20.3101C18.48 20.1701 18.4 20.0601 18.29 20.0501C17.47 19.9201 16.66 19.6001 15.94 19.1101L9.42 14.3901C9.28 14.3001 9.27 14.0701 9.39 13.9501Z",
      },
    ],
  },
  deepseek: {
    viewBox: [3.5, 5.5, 24.8, 20],
    shapes: [
      {
        kind: "path",
        d: "M27.501 8.46875C27.249 8.3457 27.1406 8.58008 26.9932 8.69922C26.9434 8.73828 26.9004 8.78906 26.8584 8.83398C26.4902 9.22852 26.0605 9.48633 25.5 9.45508C24.6787 9.41016 23.9785 9.66797 23.3594 10.2969C23.2275 9.52148 22.79 9.05859 22.125 8.76172C21.7764 8.60742 21.4238 8.45312 21.1807 8.11719C21.0098 7.87891 20.9639 7.61328 20.8779 7.35156C20.8242 7.19336 20.7695 7.03125 20.5879 7.00391C20.3906 6.97266 20.3135 7.13867 20.2363 7.27734C19.9258 7.84375 19.8066 8.46875 19.8174 9.10156C19.8447 10.5234 20.4453 11.6562 21.6367 12.4629C21.7725 12.5547 21.8076 12.6484 21.7646 12.7832C21.6836 13.0605 21.5869 13.3301 21.501 13.6074C21.4473 13.7852 21.3662 13.8242 21.1768 13.7461C20.5225 13.4727 19.957 13.0684 19.458 12.5781C18.6104 11.7578 17.8438 10.8516 16.8877 10.1426C16.6631 9.97656 16.4395 9.82227 16.207 9.67578C15.2314 8.72656 16.335 7.94727 16.5898 7.85547C16.8574 7.75977 16.6826 7.42773 15.8193 7.43164C14.957 7.43555 14.167 7.72461 13.1611 8.10938C13.0137 8.16797 12.8594 8.21094 12.7002 8.24414C11.7871 8.07227 10.8389 8.0332 9.84766 8.14453C7.98242 8.35352 6.49219 9.23633 5.39648 10.7441C4.08105 12.5547 3.77148 14.6133 4.15039 16.7617C4.54883 19.0234 5.70215 20.8984 7.47559 22.3633C9.31348 23.8809 11.4307 24.625 13.8457 24.4824C15.3125 24.3984 16.9463 24.2012 18.7881 22.6406C19.2529 22.8711 19.7402 22.9629 20.5498 23.0332C21.1729 23.0918 21.7725 23.002 22.2373 22.9062C22.9648 22.752 22.9141 22.0781 22.6514 21.9531C20.5186 20.959 20.9863 21.3633 20.5605 21.0371C21.6445 19.752 23.2783 18.418 23.917 14.0977C23.9668 13.7539 23.9238 13.5391 23.917 13.2598C23.9131 13.0918 23.9512 13.0254 24.1445 13.0059C24.6787 12.9453 25.1973 12.7988 25.6738 12.5352C27.0557 11.7793 27.6123 10.5391 27.7441 9.05078C27.7637 8.82422 27.7402 8.58789 27.501 8.46875ZM15.46 21.8613C13.3926 20.2344 12.3906 19.6992 11.9766 19.7227C11.5898 19.7441 11.6592 20.1875 11.7441 20.4766C11.833 20.7617 11.9492 20.959 12.1123 21.209C12.2246 21.375 12.3018 21.623 12 21.8066C11.334 22.2207 10.1768 21.668 10.1221 21.6406C8.77539 20.8477 7.64941 19.7988 6.85547 18.3652C6.08984 16.9844 5.64453 15.5039 5.57129 13.9238C5.55176 13.541 5.66406 13.4062 6.04297 13.3379C6.54199 13.2461 7.05762 13.2266 7.55664 13.2988C9.66602 13.6074 11.4619 14.5527 12.9668 16.0469C13.8262 16.9004 14.4766 17.918 15.1465 18.9121C15.8584 19.9688 16.625 20.9746 17.6006 21.7988C17.9443 22.0879 18.2197 22.3086 18.4824 22.4707C17.6895 22.5586 16.3652 22.5781 15.46 21.8613ZM16.4502 15.4805C16.4502 15.3105 16.5859 15.1758 16.7568 15.1758C16.7949 15.1758 16.8301 15.1836 16.8613 15.1953C16.9033 15.2109 16.9424 15.2344 16.9727 15.2695C17.0273 15.3223 17.0586 15.4004 17.0586 15.4805C17.0586 15.6504 16.9229 15.7852 16.7529 15.7852C16.582 15.7852 16.4502 15.6504 16.4502 15.4805ZM19.5273 17.0625C19.3301 17.1426 19.1328 17.2129 18.9434 17.2207C18.6494 17.2344 18.3281 17.1152 18.1533 16.9688C17.8828 16.7422 17.6895 16.6152 17.6074 16.2168C17.5732 16.0469 17.5928 15.7852 17.623 15.6348C17.6934 15.3105 17.6152 15.1035 17.3877 14.9141C17.2012 14.7598 16.9658 14.7188 16.7061 14.7188C16.6094 14.7188 16.5205 14.6758 16.4541 14.6406C16.3457 14.5859 16.2568 14.4512 16.3418 14.2852C16.3691 14.2324 16.501 14.1016 16.5322 14.0781C16.8838 13.877 17.29 13.9434 17.666 14.0938C18.0146 14.2363 18.2773 14.498 18.6562 14.8672C19.0439 15.3145 19.1133 15.4395 19.334 15.7734C19.5078 16.0371 19.667 16.3066 19.7754 16.6152C19.8408 16.8066 19.7559 16.9648 19.5273 17.0625Z",
      },
    ],
  },
  zed: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M2.25 1.5a.75.75 0 0 0-.75.75v16.5H0V2.25A2.25 2.25 0 0 1 2.25 0h20.095c1.002 0 1.504 1.212.795 1.92L10.764 14.298h3.486V12.75h1.5v1.922a1.125 1.125 0 0 1-1.125 1.125H9.264l-2.578 2.578h11.689V9h1.5v9.375a1.5 1.5 0 0 1-1.5 1.5H5.185L2.562 22.5H21.75a.75.75 0 0 0 .75-.75V5.25H24v16.5A2.25 2.25 0 0 1 21.75 24H1.655C.653 24 .151 22.788.86 22.08L13.19 9.75H9.75v1.5h-1.5V9.375A1.125 1.125 0 0 1 9.375 8.25h5.314l2.625-2.625H5.625V15h-1.5V5.625a1.5 1.5 0 0 1 1.5-1.5h13.19L21.438 1.5z",
      },
    ],
  },
  groq: {
    viewBox: [0, 0, 24, 24],
    shapes: [
      {
        kind: "path",
        d: "M12.036 2c-3.853-.035-7 3-7.036 6.781-.035 3.782 3.055 6.872 6.908 6.907h2.42v-2.566h-2.292c-2.407.028-4.38-1.866-4.408-4.23-.029-2.362 1.901-4.298 4.308-4.326h.1c2.407 0 4.358 1.915 4.365 4.278v6.305c0 2.342-1.944 4.25-4.323 4.279a4.375 4.375 0 01-3.033-1.252l-1.851 1.818A7 7 0 0012.029 22h.092c3.803-.056 6.858-3.083 6.879-6.816v-6.5C18.907 4.963 15.817 2 12.036 2z",
      },
    ],
  },
};

function resolvedProviderMark(settings: ActionSettings): ProviderMark {
  if (settings.providerMark === "hidden") return "hidden";
  if (settings.widget === "dual_limit" || settings.providerMark === "logo") return "logo";
  return "text";
}

function brandHex(provider: ProviderSnapshot): string {
  return rgbHex(provider.brand_rgb) ?? "#809fff";
}

function rgbHex(rgb: unknown): string | null {
  if (!Array.isArray(rgb) || rgb.length < 3) return null;
  return `#${rgb.slice(0, 3).map(channel => Math.max(0, Math.min(255, Number(channel) || 0)).toString(16).padStart(2, "0")).join("")}`;
}

function renderLogoShape(shape: LogoShape, color: string, opacity: string): string {
  if (shape.kind === "rect") {
    const rx = shape.rx !== undefined ? ` rx="${shape.rx}"` : "";
    return `<rect x="${shape.x}" y="${shape.y}" width="${shape.width}" height="${shape.height}"${rx} fill="none" stroke="${color}" stroke-opacity="${opacity}" stroke-width="${shape.strokeWidth}"/>`;
  }
  if (shape.strokeWidth !== undefined) {
    const linecap = shape.linecap ? ` stroke-linecap="${shape.linecap}"` : "";
    const linejoin = shape.linejoin ? ` stroke-linejoin="${shape.linejoin}"` : "";
    return `<path d="${shape.d}" fill="none" stroke="${color}" stroke-opacity="${opacity}" stroke-width="${shape.strokeWidth}"${linecap}${linejoin}/>`;
  }
  const rule = shape.evenodd ? ` fill-rule="evenodd" clip-rule="evenodd"` : "";
  return `<path d="${shape.d}" fill="${color}" fill-opacity="${opacity}"${rule}/>`;
}

function providerLogo(provider: ProviderSnapshot, size: number, settings: ActionSettings): string {
  const glyph = PROVIDER_LOGOS[provider.icon] ?? PROVIDER_LOGOS[provider.kind];
  if (!glyph) return providerBadge(provider, settings);
  const [minX, minY, width, height] = glyph.viewBox;
  const side = Math.max(width, height);
  const scale = size / side;
  const origin = (144 - size) / 2;
  const tx = origin + ((side - width) / 2 - minX) * scale;
  const ty = origin + ((side - height) / 2 - minY) * scale;
  const color = settings.coloredProviderMark ? brandHex(provider) : "#ffffff";
  const opacity = settings.coloredProviderMark ? "0.4" : "0.2";
  const shapes = glyph.shapes.map(shape => renderLogoShape(shape, color, opacity)).join("");
  const logo = `<g transform="translate(${tx} ${ty}) scale(${scale})">${shapes}</g>`;
  return logo + providerBadge(provider, settings);
}

/** Instance badge in the key's top corner, clear of rings and reset text, so same-driver keys stay distinguishable. */
function providerBadge(provider: ProviderSnapshot, settings: ActionSettings): string {
  if (!provider.badge) return "";
  const fill = settings.coloredProviderMark ? (rgbHex(provider.badge_rgb) ?? brandHex(provider)) : "#ffffff";
  const opacity = settings.coloredProviderMark ? "0.6" : "0.35";
  return `<text x="138" y="22" text-anchor="end" font-family="${fontFamily(settings)}" font-size="20" font-weight="800" fill="${fill}" fill-opacity="${opacity}">${escapeXml(provider.badge)}</text>`;
}

function providerNameMarkup(provider: ProviderSnapshot, settings: ActionSettings, y: number, fillOverride?: string): string {
  const label = provider.name;
  const size = label.length > 10 ? 10 : 12;
  const fill = fillOverride ?? (settings.coloredProviderMark ? brandHex(provider) : "#c8c8c8");
  return `<text x="72" y="${y}" text-anchor="middle" font-family="${fontFamily(settings)}" font-size="${size}" font-weight="700" fill="${fill}">${escapeXml(label)}</text>`;
}

/** Keys saved before provider instances named a Claude/Codex account here. */
type StoredSettings = Partial<ActionSettings> & { profileIds?: Record<string, unknown> };

/**
 * Former accounts became provider instances: Default is the primary instance
 * (the driver id) and any other account kept its profile id as instance id.
 */
function migrateProviderId(provider: string, profileIds: StoredSettings["profileIds"]): string {
  if (provider !== "claude" && provider !== "codex") return provider;
  const profile = profileIds?.[provider];
  return typeof profile === "string" && profile && profile !== "default" ? profile : provider;
}

/** True when stored settings still use the pre-instance account scheme. */
export function needsMigration(settings: StoredSettings | undefined): boolean {
  return settings !== undefined && "profileIds" in settings;
}

export function normalizeSettings(input: StoredSettings | undefined): ActionSettings {
  const { profileIds, ...settings } = input ?? {};
  const provider = typeof settings.provider === "string" && settings.provider
    ? migrateProviderId(settings.provider, profileIds)
    : DEFAULT_SETTINGS.provider;
  const cycleProviders = settings.cycleProviders?.length
    ? [...new Set(settings.cycleProviders.filter(Boolean).map(id => migrateProviderId(id, profileIds)))]
    : DEFAULT_SETTINGS.cycleProviders;
  const legacyMetricIds = settings?.metricIds?.filter(Boolean) ?? [];
  const widget = normalizeWidget(
    settings?.widget ?? (legacyMetricIds.length > 1 ? "dual_limit" : DEFAULT_SETTINGS.widget),
  );
  const resetDisplay = normalizeResetDisplay(
    settings?.resetDisplay
      ?? (settings?.presentation === "reset_time"
        ? "time"
        : settings?.showCountdown === false ? "hidden" : DEFAULT_SETTINGS.resetDisplay),
  );
  return {
    ...DEFAULT_SETTINGS,
    ...settings,
    provider,
    widget,
    singleMetricId: settings?.singleMetricId ?? legacyMetricIds[0] ?? DEFAULT_SETTINGS.singleMetricId,
    presentation: normalizePresentation(settings?.presentation ?? DEFAULT_SETTINGS.presentation),
    resetDisplay,
    showPercentSymbol: settings?.showPercentSymbol !== false,
    showPace: settings?.showPace !== false,
    font: normalizeFont(settings?.font),
    providerMark: normalizeProviderMark(settings?.providerMark, widget),
    coloredProviderMark: settings?.coloredProviderMark === true,
    metricIds: legacyMetricIds.length ? legacyMetricIds : DEFAULT_SETTINGS.metricIds,
    cycleProviders,
    cycleIndex: Math.max(0, settings?.cycleIndex ?? 0),
  };
}

export function activeProvider(settings: ActionSettings): string {
  if (settings.clickAction !== "cycle_provider" || settings.cycleProviders.length === 0) {
    return settings.provider;
  }
  return settings.cycleProviders[settings.cycleIndex % settings.cycleProviders.length] ?? settings.provider;
}

/** Select by instance identity; a removed instance never borrows another's quota. */
export function selectedProvider(snapshot: SnapshotResponse | null, settings: ActionSettings): ProviderSnapshot | null {
  const providerId = activeProvider(settings);
  return snapshot?.providers.find(item => item.id === providerId) ?? null;
}

interface MetricRow {
  label: string;
  window: WindowSnapshot;
}

function escapeXml(value: string): string {
  const escaped: Record<string, string> = {
    "<": "&lt;",
    ">": "&gt;",
    "&": "&amp;",
    "'": "&apos;",
    "\"": "&quot;",
  };
  return value.replace(/[<>&'\"]/g, character => escaped[character] ?? character);
}

function statusColor(remaining: number | null): string {
  if (remaining === null) return "#8490a3";
  if (remaining <= 15) return "#e64a48";
  if (remaining <= 50) return "#f59e0b";
  return "#34bc84";
}

function darkenStatusColor(color: string): string {
  const channels = color.match(/^#([0-9a-f]{6})$/i)?.[1];
  if (!channels) return "#35404e";
  const rgb = channels.match(/../g)?.map(channel => Math.round(Number.parseInt(channel, 16) * 0.38));
  if (!rgb || rgb.length !== 3) return "#35404e";
  return `#${rgb.map(channel => channel.toString(16).padStart(2, "0")).join("")}`;
}

const FILL_TEXT_MAX_WIDTH = 144 * 0.9;

/** Keep fill-canvas type inside 90% of the available slot. */
function fillFittedSize(text: string, base: number, maxWidth = FILL_TEXT_MAX_WIDTH): number {
  const digitEm = 0.64;
  const symbolEm = text.includes("%") ? 0.82 : 0;
  const digits = text.replace("%", "").length;
  const width = (digits * digitEm + symbolEm) * base;
  const floor = Math.min(18, base);
  if (width <= maxWidth) return base;
  return Math.max(floor, Math.round(base * maxWidth / width));
}

function fillCanvasName(provider: ProviderSnapshot, settings: ActionSettings, fill: string): string {
  const label = provider.name;
  let size = label.length > 10 ? 14 : 17;
  const estimated = label.length * size * 0.52;
  if (estimated > FILL_TEXT_MAX_WIDTH) {
    size = Math.max(11, Math.round(size * FILL_TEXT_MAX_WIDTH / estimated));
  }
  return `<text x="72" y="28" text-anchor="middle" font-family="${fontFamily(settings)}" font-size="${size}" font-weight="700" fill="${fill}">${escapeXml(label)}</text>`;
}

function fillCanvasOverlay(
  settings: ActionSettings,
  provider: ProviderSnapshot,
  percent: string,
  reset: { label: string; value: string } | null,
  textColor: string,
  showName: boolean,
): string {
  const font = fontFamily(settings);
  const percentSize = fillFittedSize(percent, reset ? 48 : 54);
  // Optical center of the key; name/reset overlay without shifting this.
  const percentY = Math.round(72 + percentSize * 0.36);
  const name = showName ? fillCanvasName(provider, settings, textColor) : "";
  const percentMarkup = `<text x="72" y="${percentY}" text-anchor="middle" font-family="${font}" font-size="${percentSize}" font-weight="700" fill="${textColor}">${escapeXml(percent)}</text>`;
  const resetMarkup = reset
    ? `<text x="72" y="128" text-anchor="middle" font-family="${font}" font-size="22" font-weight="600" fill="${textColor}">${escapeXml(reset.value)}</text>`
    : "";
  return `${name}${percentMarkup}${resetMarkup}`;
}

function textColorForBackground(color: string): string {
  const channels = color.match(/^#([0-9a-f]{6})$/i)?.[1];
  if (!channels) return "#f7f9fc";
  const rgb = channels.match(/../g)?.map(channel => Number.parseInt(channel, 16) / 255);
  if (!rgb || rgb.length !== 3) return "#f7f9fc";
  const luminance = rgb
    .map(channel => channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4)
    .reduce((total, channel, index) => total + channel * [0.2126, 0.7152, 0.0722][index], 0);
  return luminance > 0.179 ? "#101820" : "#f7f9fc";
}

const DEPLETED_RING = "#e64a48";

function hasWindowData(window: WindowSnapshot): boolean {
  return window.used_percent !== null || window.resets_at !== null;
}

function defaultMetricIds(provider: ProviderSnapshot): string[] {
  return provider.metrics
    .filter(metric => hasWindowData(metric.window))
    .map(metric => metric.id)
    .slice(0, 3);
}

export function watchedMetrics(provider: ProviderSnapshot, settings: ActionSettings): MetricSnapshot[] {
  const limit = settings.widget === "single_limit" ? 1 : 2;
  const configuredIds = settings.widget === "single_limit"
    ? [settings.singleMetricId || settings.metricIds[0] || defaultMetricIds(provider)[0]]
    : (settings.metricIds.length ? settings.metricIds : defaultMetricIds(provider)).slice(0, 2);
  const matched = configuredIds
    .filter((id): id is string => Boolean(id))
    .map(id => provider.metrics.find(metric => metric.id === id))
    .filter((metric): metric is MetricSnapshot => metric !== undefined);
  if (matched.length || settings.clickAction !== "cycle_provider" || provider.id === settings.provider) {
    return matched;
  }
  const bySuffix = configuredIds
    .filter((id): id is string => Boolean(id))
    .map(id => {
      const dot = id.indexOf(".");
      if (dot < 0) return undefined;
      const suffix = id.slice(dot + 1);
      return provider.metrics.find(metric => metric.id === `${provider.kind}.${suffix}`);
    })
    .filter((metric): metric is MetricSnapshot => metric !== undefined);
  if (bySuffix.length) {
    return bySuffix.slice(0, limit);
  }
  return provider.metrics.filter(metric => hasWindowData(metric.window)).slice(0, limit);
}

function displayedValue(row: MetricRow, settings: ActionSettings): number | null {
  return settings.valueMode === "used"
    ? (row.window.used_total ?? row.window.used_percent)
    : (row.window.remaining_total ?? row.window.remaining_percent);
}

function fillPercent(row: MetricRow, settings: ActionSettings): number | null {
  if (row.window.capacity != null && row.window.capacity > 0) {
    const total = settings.valueMode === "used" ? row.window.used_total : row.window.remaining_total;
    return total == null ? null : Math.max(0, Math.min(100, (total / row.window.capacity) * 100));
  }
  const raw = settings.valueMode === "used" ? row.window.used_percent : row.window.remaining_percent;
  return raw == null ? null : Math.max(0, Math.min(100, raw));
}

/** Even-burn marker, matching Minibar's `LimitWindow::pace_tip`. Indicator only — no copy. */
function pacePercent(window: WindowSnapshot, showUsed: boolean, now = Date.now()): number | null {
  const durationMinutes = window.duration_minutes;
  if (durationMinutes == null || durationMinutes <= 0) return null;
  if (!window.resets_at || window.used_percent == null) return null;
  const resetAt = Date.parse(window.resets_at);
  if (Number.isNaN(resetAt)) return null;
  const durationSecs = durationMinutes * 60;
  const timeUntilReset = (resetAt - now) / 1000;
  if (timeUntilReset <= 0 || timeUntilReset > durationSecs) return null;
  const elapsed = Math.min(durationSecs, Math.max(0, durationSecs - timeUntilReset));
  const expectedUsed = Math.min(100, Math.max(0, (elapsed / durationSecs) * 100));
  if (expectedUsed < 3) return null;
  return showUsed ? expectedUsed : 100 - expectedUsed;
}

function rowPacePercent(row: MetricRow, settings: ActionSettings): number | null {
  if (!settings.showPace) return null;
  return pacePercent(row.window, settings.valueMode === "used");
}

function formatPercent(value: number | null, settings: ActionSettings): string {
  if (value === null) return "?";
  return settings.showPercentSymbol ? `${value}%` : String(value);
}

function fittedFontSize(text: string, base: number): number {
  if (text.length >= 5) return Math.max(15, base - 10);
  if (text.length >= 4) return Math.max(18, base - 6);
  if (text.length >= 3) return Math.max(20, base - 2);
  return base;
}

function remainingResetMs(reset: string | null): number | null {
  if (!reset) return null;
  const parsed = Date.parse(reset);
  if (Number.isNaN(parsed)) return null;
  return parsed - Date.now();
}

function countdownParts(reset: string | null): { days: string; hours: string; minutes: string } | null {
  const remainingMs = remainingResetMs(reset);
  if (remainingMs === null || remainingMs <= 0) return null;
  const totalMinutes = Math.ceil(remainingMs / 60_000);
  return {
    days: String(Math.floor(totalMinutes / 1_440)),
    hours: String(Math.floor((totalMinutes % 1_440) / 60)).padStart(2, "0"),
    minutes: String(totalMinutes % 60).padStart(2, "0"),
  };
}

function formatCountdownClock(reset: string | null): string | null {
  const parts = countdownParts(reset);
  if (!parts) return null;
  if (parts.days === "0") return `${Number(parts.hours)}:${parts.minutes}`;
  return `${parts.days}:${parts.hours}:${parts.minutes}`;
}

function hasActiveReset(window: WindowSnapshot): boolean {
  if (window.duration_minutes === 0) return false;
  const remainingMs = remainingResetMs(window.resets_at);
  return remainingMs !== null && remainingMs > 0;
}

function resetCopy(window: WindowSnapshot, display: ResetDisplay): { label: string; value: string } | null {
  if (display === "hidden" || !hasActiveReset(window)) return null;
  if (display === "time") {
    return { label: "reset time", value: formatResetTime(window.resets_at) };
  }
  const value = formatCountdownClock(window.resets_at);
  if (!value) return null;
  return { label: "reset in", value };
}

function formatResetTime(reset: string | null): string {
  if (!reset) return "?";
  return new Date(reset).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

function nearestReset(rows: MetricRow[], display: ResetDisplay): string | null {
  const next = rows.map(row => row.window).filter(hasActiveReset)
    .sort((a, b) => Date.parse(a.resets_at!) - Date.parse(b.resets_at!))[0];
  return next ? resetCopy(next, display)?.value ?? null : null;
}

function svg(body: string): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">${body}</svg>`;
}

function pluginRoot(): string {
  const dirname = (globalThis as { __dirname?: string }).__dirname
    ?? path.dirname(process.argv[1] ?? process.cwd());
  return path.join(dirname, "..");
}

let cachedMinibarLogo: string | null = null;

function minibarLogoSvg(): string {
  if (cachedMinibarLogo) return cachedMinibarLogo;
  const size = Math.round(144 * 0.9);
  const origin = (144 - size) / 2;
  try {
    const png = readFileSync(path.join(pluginRoot(), "imgs", "actions", "quota-indicator@2x.png"));
    const href = `data:image/png;base64,${png.toString("base64")}`;
    cachedMinibarLogo = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="144" height="144" viewBox="0 0 144 144"><rect width="144" height="144" fill="#000"/><image href="${href}" xlink:href="${href}" x="${origin}" y="${origin}" width="${size}" height="${size}" preserveAspectRatio="xMidYMid meet"/></svg>`;
  } catch {
    cachedMinibarLogo = svg(`<rect width="144" height="144" fill="#000"/>`);
  }
  return cachedMinibarLogo;
}

function renderNoData(settings: ActionSettings): string {
  return svg(`<text x="72" y="88" text-anchor="middle" font-family="${fontFamily(settings)}" font-size="62" font-weight="700" fill="#8490a3">?</text>`);
}

function renderNumbers(rows: MetricRow[], settings: ActionSettings): string {
  const fontSize = rows.length === 1 ? 72 : rows.length === 2 ? 54 : 40;
  const positions = rows.length === 1 ? [86] : rows.length === 2 ? [63, 108] : [48, 84, 120];
  const font = fontFamily(settings);
  const numbers = rows.map((row, index) => {
    const value = displayedValue(row, settings);
    const text = formatPercent(value, settings);
    const rowFontSize = text.length >= 4 ? fillFittedSize(text, fontSize) : fontSize;
    return `<text x="72" y="${positions[index]}" text-anchor="middle" font-family="${font}" font-size="${rowFontSize}" font-weight="700" fill="${statusColor(row.window.remaining_percent)}">${text}</text>`;
  }).join("");
  const reset = nearestReset(rows, settings.resetDisplay);
  const footer = reset ? `<text x="72" y="140" text-anchor="middle" font-family="${font}" font-size="12" fill="#8490a3">${escapeXml(reset)}</text>` : "";
  return svg(`${numbers}${footer}`);
}

function renderBars(rows: MetricRow[], settings: ActionSettings): string {
  const barHeight = rows.length === 1 ? 18 : rows.length === 2 ? 14 : 10;
  const gap = rows.length === 1 ? 0 : rows.length === 2 ? 15 : 12;
  const totalHeight = rows.length * barHeight + (rows.length - 1) * gap;
  const firstY = (112 - totalHeight) / 2;
  const bars = rows.map((row, index) => {
    const value = fillPercent(row, settings) ?? 0;
    const y = firstY + index * (barHeight + gap);
    const color = statusColor(row.window.remaining_percent);
    const pace = rowPaceMarkup(row, settings, percent => horizontalFillPace(12, y, 120, barHeight, percent, "full"));
    return `<rect x="12" y="${y}" width="120" height="${barHeight}" rx="${barHeight / 2}" fill="#35404e"/><rect x="12" y="${y}" width="${1.2 * value}" height="${barHeight}" rx="${barHeight / 2}" fill="${color}"/>${pace}`;
  }).join("");
  const reset = nearestReset(rows, settings.resetDisplay);
  const footer = reset ? `<text x="72" y="137" text-anchor="middle" font-family="${fontFamily(settings)}" font-size="12" fill="#8490a3">${escapeXml(reset)}</text>` : "";
  return svg(`${bars}${footer}`);
}

function progressFill(value: number | null, color: string, orientation: "horizontal" | "vertical", x = 0, y = 0, width = 144, height = 144): string {
  if (value === null || value <= 0) return "";
  const clamped = Math.max(0, Math.min(100, value));
  if (orientation === "horizontal") {
    return `<rect x="${x}" y="${y}" width="${(width * clamped / 100).toFixed(2)}" height="${height}" fill="${color}"/>`;
  }
  const filledHeight = height * clamped / 100;
  return `<rect x="${x}" y="${(y + height - filledHeight).toFixed(2)}" width="${width}" height="${filledHeight.toFixed(2)}" fill="${color}"/>`;
}

const PACE_STROKE = 2;
const PACE_COLOR = "#ffffff";
/** Short tick on full-key fills so the marker does not become a full-canvas stripe. */
const PACE_TICK_LARGE = 16;

function paceLine(x1: number, y1: number, x2: number, y2: number): string {
  return `<line x1="${x1.toFixed(2)}" y1="${y1.toFixed(2)}" x2="${x2.toFixed(2)}" y2="${y2.toFixed(2)}" stroke="${PACE_COLOR}" stroke-width="${PACE_STROKE}" stroke-linecap="round"/>`;
}

/** Vertical tick on a left-to-right fill. `full` spans the track; `small` is a centered stub. */
function horizontalFillPace(
  x: number,
  y: number,
  width: number,
  height: number,
  percent: number,
  span: "full" | "small",
): string {
  const px = x + width * Math.max(0, Math.min(100, percent)) / 100;
  if (span === "full") return paceLine(px, y, px, y + height);
  const tick = Math.min(PACE_TICK_LARGE, height);
  const mid = y + height / 2;
  return paceLine(px, mid - tick / 2, px, mid + tick / 2);
}

/** Horizontal tick on a bottom-to-top fill. `full` spans the track; `small` is a centered stub. */
function verticalFillPace(
  x: number,
  y: number,
  width: number,
  height: number,
  percent: number,
  span: "full" | "small",
): string {
  const py = y + height * (1 - Math.max(0, Math.min(100, percent)) / 100);
  if (span === "full") return paceLine(x, py, x + width, py);
  const tick = Math.min(PACE_TICK_LARGE, width);
  const mid = x + width / 2;
  return paceLine(mid - tick / 2, py, mid + tick / 2, py);
}

/** Radial tick through a ring stroke — same length as the stroke width. */
function ringPaceTick(cx: number, cy: number, radius: number, percent: number, strokeWidth: number): string {
  const theta = -Math.PI / 2 + (Math.max(0, Math.min(100, percent)) / 100) * 2 * Math.PI;
  const half = strokeWidth / 2;
  const inner = radius - half;
  const outer = radius + half;
  const cos = Math.cos(theta);
  const sin = Math.sin(theta);
  return paceLine(cx + inner * cos, cy + inner * sin, cx + outer * cos, cy + outer * sin);
}

function rowPaceMarkup(
  row: MetricRow,
  settings: ActionSettings,
  draw: (percent: number) => string,
): string {
  const percent = rowPacePercent(row, settings);
  return percent === null ? "" : draw(percent);
}

function progressTextColor(value: number | null, color: string, orientation: "horizontal" | "vertical"): string {
  if (value === null) return "#f7f9fc";
  const clamped = Math.max(0, Math.min(100, value));
  if (orientation === "vertical" && clamped > 8) return textColorForBackground(color);
  if (orientation === "horizontal" && clamped >= 50) return textColorForBackground(color);
  return "#f7f9fc";
}

function renderSolid(rows: MetricRow[], settings: ActionSettings, provider: ProviderSnapshot): string {
  const font = fontFamily(settings);
  const mark = resolvedProviderMark(settings);
  const watermark = mark === "logo" ? providerLogo(provider, 101, settings) : "";
  if (rows.length === 1) {
    const row = rows[0];
    const color = statusColor(row.window.remaining_percent);
    const textColor = textColorForBackground(color);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const overlay = fillCanvasOverlay(settings, provider, percent, reset, textColor, mark === "text");
    return svg(`<rect width="144" height="144" fill="${color}"/>${watermark}${overlay}`);
  }

  const bandHeight = 144 / rows.length;
  const body = rows.map((row, index) => {
    const color = statusColor(row.window.remaining_percent);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const showReset = reset !== null && rows.length === 2;
    const fontSize = fillFittedSize(percent, showReset ? 32 : rows.length === 2 ? 40 : 26);
    const y = bandHeight * index;
    const textColor = textColorForBackground(color);
    const baseline = showReset
      ? y + bandHeight / 2 + fontSize * 0.22
      : y + bandHeight / 2 + fontSize * 0.36;
    const resetMarkup = showReset && reset
      ? `<text x="72" y="${(y + bandHeight - 11).toFixed(1)}" text-anchor="middle" font-family="${font}" font-size="15" font-weight="600" fill="${textColor}">${escapeXml(reset.value)}</text>`
      : "";
    return `<rect x="0" y="${y}" width="144" height="${bandHeight}" fill="${color}"/><text x="72" y="${baseline.toFixed(1)}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${textColor}">${escapeXml(percent)}</text>${resetMarkup}`;
  }).join("");
  return svg(`${body}${watermark}`);
}

function renderProgress(rows: MetricRow[], settings: ActionSettings, provider: ProviderSnapshot, orientation: "horizontal" | "vertical"): string {
  const font = fontFamily(settings);
  const mark = resolvedProviderMark(settings);
  const watermark = mark === "logo" ? providerLogo(provider, 101, settings) : "";
  if (rows.length === 1) {
    const row = rows[0];
    const color = statusColor(row.window.remaining_percent);
    const fillVal = fillPercent(row, settings);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const textColor = progressTextColor(fillVal, color, orientation);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const overlay = fillCanvasOverlay(settings, provider, percent, reset, textColor, mark === "text");
    const track = `<rect width="144" height="144" fill="${darkenStatusColor(color)}"/>`;
    const fill = progressFill(fillVal, color, orientation);
    const pace = rowPaceMarkup(row, settings, p => orientation === "horizontal"
      ? horizontalFillPace(0, 0, 144, 144, p, "small")
      : verticalFillPace(0, 0, 144, 144, p, "small"));
    return svg(`${track}${fill}${watermark}${pace}${overlay}`);
  }

  const segmentSize = 144 / rows.length;
  const body = rows.map((row, index) => {
    const color = statusColor(row.window.remaining_percent);
    const fillVal = fillPercent(row, settings);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const showReset = reset !== null && rows.length === 2 && orientation === "horizontal";
    const slotWidth = orientation === "vertical" ? segmentSize : 144;
    const fontSize = fillFittedSize(
      percent,
      orientation === "vertical" ? 22 : showReset ? 28 : rows.length === 2 ? 34 : 24,
      slotWidth * 0.9,
    );
    if (orientation === "horizontal") {
      const y = segmentSize * index;
      const textY = showReset
        ? y + segmentSize / 2 + fontSize * 0.22
        : y + segmentSize / 2 + fontSize * 0.36;
      const resetMarkup = showReset && reset
        ? `<text x="72" y="${(y + segmentSize - 10).toFixed(1)}" text-anchor="middle" font-family="${font}" font-size="15" font-weight="600" fill="${progressTextColor(fillVal, color, orientation)}">${escapeXml(reset.value)}</text>`
        : "";
      const pace = rowPaceMarkup(row, settings, p => horizontalFillPace(0, y, 144, segmentSize, p, "small"));
      return `<rect x="0" y="${y}" width="144" height="${segmentSize}" fill="${darkenStatusColor(color)}"/>${progressFill(fillVal, color, orientation, 0, y, 144, segmentSize)}${pace}<text x="72" y="${textY.toFixed(1)}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${progressTextColor(fillVal, color, orientation)}">${escapeXml(percent)}</text>${resetMarkup}`;
    }
    const x = segmentSize * index;
    const textX = x + segmentSize / 2;
    const textY = 72 + fontSize * 0.36;
    const pace = rowPaceMarkup(row, settings, p => verticalFillPace(x, 0, segmentSize, 144, p, "small"));
    return `<rect x="${x}" y="0" width="${segmentSize}" height="144" fill="${darkenStatusColor(color)}"/>${progressFill(fillVal, color, orientation, x, 0, segmentSize, 144)}${pace}<text x="${textX}" y="${textY}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${progressTextColor(fillVal, color, orientation)}">${escapeXml(percent)}</text>`;
  }).join("");
  return svg(`${body}${watermark}`);
}

function renderProgressRail(rows: MetricRow[], settings: ActionSettings, provider: ProviderSnapshot): string {
  const font = fontFamily(settings);
  const mark = resolvedProviderMark(settings);
  const watermark = mark === "logo" ? providerLogo(provider, 101, settings) : "";
  const railWidth = Math.round(144 * 0.10);
  const textX = railWidth + 8;
  const textMax = (144 - textX - 8) * 0.9;

  if (rows.length === 1) {
    const row = rows[0];
    const color = statusColor(row.window.remaining_percent);
    const fillVal = fillPercent(row, settings);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const percentSize = fillFittedSize(percent, reset ? 40 : 46, textMax);
    const percentY = Math.round(72 + percentSize * 0.36);
    const nameColor = settings.coloredProviderMark ? brandHex(provider) : "#c8c8c8";
    const name = mark === "text"
      ? `<text x="${textX}" y="30" text-anchor="start" font-family="${font}" font-size="${provider.name.length > 10 ? 14 : 17}" font-weight="700" fill="${nameColor}">${escapeXml(provider.name)}</text>`
      : "";
    const resetMarkup = reset
      ? `<text x="${textX}" y="128" text-anchor="start" font-family="${font}" font-size="22" font-weight="600" fill="#ececec">${escapeXml(reset.value)}</text>`
      : "";
    const track = `<rect x="0" y="0" width="${railWidth}" height="144" fill="${darkenStatusColor(color)}"/>`;
    const fill = progressFill(fillVal, color, "vertical", 0, 0, railWidth, 144);
    const pace = rowPaceMarkup(row, settings, p => verticalFillPace(0, 0, railWidth, 144, p, "full"));
    return svg(`<rect width="144" height="144" fill="#000"/>${track}${fill}${pace}${watermark}${name}<text x="${textX}" y="${percentY}" text-anchor="start" font-family="${font}" font-size="${percentSize}" font-weight="700" fill="${color}">${escapeXml(percent)}</text>${resetMarkup}`);
  }

  const bandHeight = 144 / rows.length;
  const body = rows.map((row, index) => {
    const color = statusColor(row.window.remaining_percent);
    const fillVal = fillPercent(row, settings);
    const percent = formatPercent(displayedValue(row, settings), settings);
    const reset = resetCopy(row.window, settings.resetDisplay);
    const showReset = reset !== null && rows.length === 2;
    const fontSize = fillFittedSize(percent, showReset ? 24 : rows.length === 2 ? 30 : 22, textMax);
    const y = bandHeight * index;
    const textY = showReset
      ? y + bandHeight / 2 + fontSize * 0.18
      : y + bandHeight / 2 + fontSize * 0.36;
    const resetMarkup = showReset && reset
      ? `<text x="${textX}" y="${(y + bandHeight - 10).toFixed(1)}" text-anchor="start" font-family="${font}" font-size="16" font-weight="600" fill="#ececec">${escapeXml(reset.value)}</text>`
      : "";
    const pace = rowPaceMarkup(row, settings, p => verticalFillPace(0, y, railWidth, bandHeight, p, "full"));
    return `<rect x="0" y="${y}" width="${railWidth}" height="${bandHeight}" fill="${darkenStatusColor(color)}"/>${progressFill(fillVal, color, "vertical", 0, y, railWidth, bandHeight)}${pace}<text x="${textX}" y="${textY.toFixed(1)}" text-anchor="start" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${color}">${escapeXml(percent)}</text>${resetMarkup}`;
  }).join("");
  return svg(`<rect width="144" height="144" fill="#000"/>${watermark}${body}`);
}

function renderRings(rows: MetricRow[], settings: ActionSettings, provider: ProviderSnapshot): string {
  if (rows.length === 1) return renderSingleRing(rows[0], settings, provider);
  return renderDualRings(rows, settings, provider);
}

/** Progress ring: dark near 12-o'clock (zero), solid stop at the current value. */
function fadedRingArc(cx: number, cy: number, radius: number, value: number, color: string, strokeWidth: number): string {
  const track = `<circle cx="${cx}" cy="${cy}" r="${radius}" fill="none" stroke="#111" stroke-width="${strokeWidth}"/>`;
  // Missing data: track only. Actual 0%: a full red ring so depletion is obvious.
  if (value < 0) return track;
  const clamped = Math.max(0, Math.min(100, value));
  if (clamped <= 0) {
    return `${track}<circle cx="${cx}" cy="${cy}" r="${radius}" fill="none" stroke="${DEPLETED_RING}" stroke-width="${strokeWidth}"/>`;
  }
  if (clamped >= 100) {
    return `${track}<circle cx="${cx}" cy="${cy}" r="${radius}" fill="none" stroke="${color}" stroke-width="${strokeWidth}"/>`;
  }

  const circumference = 2 * Math.PI * radius;
  const progressLen = circumference * clamped / 100;
  // Fade occupies the start of the arc; keep a solid head so the stop stays readable.
  const fadeLen = Math.min(progressLen * 0.32, circumference * 0.22, Math.max(0, progressLen - circumference * 0.08));
  const solidLen = Math.max(0, progressLen - fadeLen);
  const rotate = `transform="rotate(-90 ${cx} ${cy})"`;
  const base = `cx="${cx}" cy="${cy}" r="${radius}" fill="none" stroke="${color}" stroke-width="${strokeWidth}" stroke-linecap="butt" ${rotate}`;

  const parts: string[] = [track];
  const fadeSteps = 18;
  for (let i = 0; i < fadeSteps; i++) {
    const t0 = i / fadeSteps;
    const t1 = (i + 1) / fadeSteps;
    const start = fadeLen * t0;
    const segLen = Math.max(0.75, fadeLen * (t1 - t0) + 0.6);
    // Dark at zero, ramping up toward the stop.
    const opacity = 0.12 + 0.88 * Math.pow(t0, 1.1);
    parts.push(
      `<circle ${base} stroke-opacity="${opacity.toFixed(3)}" stroke-dasharray="${segLen.toFixed(2)} ${circumference.toFixed(2)}" stroke-dashoffset="${(-start).toFixed(2)}"/>`,
    );
  }

  if (solidLen > 0.5) {
    parts.push(`<circle ${base} stroke-dasharray="${solidLen} ${circumference}" stroke-dashoffset="${(-fadeLen).toFixed(2)}"/>`);
  }

  const theta = -Math.PI / 2 + (clamped / 100) * 2 * Math.PI;
  const capX = cx + radius * Math.cos(theta);
  const capY = cy + radius * Math.sin(theta);
  parts.push(`<circle cx="${capX.toFixed(2)}" cy="${capY.toFixed(2)}" r="${(strokeWidth / 2).toFixed(2)}" fill="${color}"/>`);

  return parts.join("");
}

function renderSingleRing(row: MetricRow, settings: ActionSettings, provider: ProviderSnapshot): string {
  const {value, percent, color} = ringValue(row, settings);
  const fontSize = fittedFontSize(percent, 36);
  const reset = resetCopy(row.window, settings.resetDisplay);
  const mark = resolvedProviderMark(settings);
  // Stream Deck key canvas is 144x144. Stroke sits 4px in from the edge.
  const strokeWidth = 11;
  const radius = 72 - 4 - strokeWidth / 2;
  const percentY = Math.round(72 + fontSize * 0.36);
  const resetY = 72 + radius - strokeWidth / 2 - 14;
  const font = fontFamily(settings);
  const watermark = mark === "logo" ? providerLogo(provider, 101, settings) : "";
  const nameMarkup = mark === "text" ? providerNameMarkup(provider, settings, 40) : "";
  const percentMarkup = `<text x="72" y="${percentY}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="#ffffff">${escapeXml(percent)}</text>`;
  const resetMarkup = reset
    ? `<text x="72" y="${resetY}" text-anchor="middle" font-family="${font}" font-size="21" fill="#ececec">${escapeXml(reset.value)}</text>`
    : "";
  const pace = rowPaceMarkup(row, settings, p => ringPaceTick(72, 72, radius, p, strokeWidth));
  return svg(`<rect width="144" height="144" fill="#000"/>${watermark}${fadedRingArc(72, 72, radius, value, color, strokeWidth)}${pace}${nameMarkup}${percentMarkup}${resetMarkup}`);
}

function ringValue(row: MetricRow, settings: ActionSettings): { value: number; percent: string; color: string } {
  const fillVal = fillPercent(row, settings);
  return {
    value: fillVal === null || (fillVal === 0 && settings.valueMode === "used") ? -1 : fillVal,
    percent: formatPercent(displayedValue(row, settings), settings),
    color: statusColor(row.window.remaining_percent),
  };
}

function renderDualRings(rows: MetricRow[], settings: ActionSettings, provider: ProviderSnapshot): string {
  const outer = ringValue(rows[0], settings);
  const inner = ringValue(rows[1], settings);
  // Same edge inset and stroke as the single-limit key; inner ring sits one stroke + gap inside.
  const strokeWidth = 11;
  const outerRadius = 72 - 4 - strokeWidth / 2;
  const innerRadius = outerRadius - strokeWidth - 6;
  const outerSize = fittedFontSize(outer.percent, 26);
  const innerSize = fittedFontSize(inner.percent, 20);
  const font = fontFamily(settings);
  const watermark = resolvedProviderMark(settings) === "logo" ? providerLogo(provider, 101, settings) : "";
  const labels = `<text x="72" y="66" text-anchor="middle" font-family="${font}" font-size="${outerSize}" font-weight="700" fill="${outer.color}">${escapeXml(outer.percent)}</text><text x="72" y="94" text-anchor="middle" font-family="${font}" font-size="${innerSize}" font-weight="700" fill="${inner.color}">${escapeXml(inner.percent)}</text>`;
  const outerPace = rowPaceMarkup(rows[0], settings, p => ringPaceTick(72, 72, outerRadius, p, strokeWidth));
  const innerPace = rowPaceMarkup(rows[1], settings, p => ringPaceTick(72, 72, innerRadius, p, strokeWidth));
  return svg(`<rect width="144" height="144" fill="#000"/>${watermark}${fadedRingArc(72, 72, outerRadius, outer.value, outer.color, strokeWidth)}${fadedRingArc(72, 72, innerRadius, inner.value, inner.color, strokeWidth)}${outerPace}${innerPace}${labels}`);
}

function renderResetTime(rows: MetricRow[], settings: ActionSettings): string {
  const fontSize = rows.length === 1 ? 48 : rows.length === 2 ? 36 : 27;
  const positions = rows.length === 1 ? [88] : rows.length === 2 ? [66, 108] : [48, 84, 120];
  const font = fontFamily(settings);
  const times = rows.map((row, index) => `<text x="72" y="${positions[index]}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${statusColor(row.window.remaining_percent)}">${formatResetTime(row.window.resets_at)}</text>`).join("");
  return svg(times);
}

function renderResetCountdown(rows: MetricRow[], settings: ActionSettings): string {
  const font = fontFamily(settings);
  if (rows.length === 1) {
    const clock = formatCountdownClock(rows[0].window.resets_at);
    if (!clock) return renderNoData(settings);
    const color = statusColor(rows[0].window.remaining_percent);
    const fontSize = fillFittedSize(clock, 44);
    return svg(`<text x="72" y="88" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${color}">${escapeXml(clock)}</text>`);
  }
  const positions = rows.length === 2 ? [66, 108] : [48, 84, 120];
  const times = rows.map((row, index) => {
    const clock = formatCountdownClock(row.window.resets_at);
    if (!clock) return "";
    const fontSize = fillFittedSize(clock, rows.length === 2 ? 28 : 22);
    return `<text x="72" y="${positions[index]}" text-anchor="middle" font-family="${font}" font-size="${fontSize}" font-weight="700" fill="${statusColor(row.window.remaining_percent)}">${escapeXml(clock)}</text>`;
  }).join("");
  return svg(times);
}

function renderSvg(provider: ProviderSnapshot | null, settings: ActionSettings): string {
  if (!provider) return renderNoData(settings);
  const rows = watchedMetrics(provider, settings);
  if (rows.length === 0) return renderNoData(settings);
  switch (settings.presentation) {
    case "numbers":
      return renderNumbers(rows, settings);
    case "bars":
      return renderBars(rows, settings);
    case "solid":
      return renderSolid(rows, settings, provider);
    case "progress_horizontal":
      return renderProgress(rows, settings, provider, "horizontal");
    case "progress_vertical":
      return renderProgress(rows, settings, provider, "vertical");
    case "progress_rail":
      return renderProgressRail(rows, settings, provider);
    case "reset_time":
      return renderResetTime(rows, settings);
    case "reset_countdown":
      return renderResetCountdown(rows, settings);
    case "rings":
    default:
      return renderRings(rows, settings, provider);
  }
}

export function renderIndicator(snapshot: SnapshotResponse | null, settings: ActionSettings, connected: boolean): string {
  if (!connected) return `data:image/svg+xml,${encodeURIComponent(minibarLogoSvg())}`;
  const provider = selectedProvider(snapshot, settings);
  return `data:image/svg+xml,${encodeURIComponent(renderSvg(provider, settings))}`;
}
