export interface SentinelWebTheme {
  id: string;
  name: string;
  bg0_h: string;
  bg0: string;
  bg1: string;
  bg2: string;
  fg0: string;
  fg1: string;
  muted: string;
  accent: string;
  yellow: string;
  green: string;
  aqua: string;
  blue: string;
  purple: string;
  red: string;
}

export const SENTINEL_THEMES: SentinelWebTheme[] = [
  {
    id: 'gruvbox-dark',
    name: 'Gruvbox Dark',
    bg0_h: '#1d2021',
    bg0: '#282828',
    bg1: '#3c3836',
    bg2: '#504945',
    fg0: '#fbf1c7',
    fg1: '#ebdbb2',
    muted: '#a89984',
    accent: '#fe8019',
    yellow: '#fabd2f',
    green: '#b8bb26',
    aqua: '#8ec07c',
    blue: '#83a598',
    purple: '#d3869b',
    red: '#fb4934',
  },
  {
    id: 'sentinel-obsidian',
    name: 'Sentinel Obsidian',
    bg0_h: '#090d14',
    bg0: '#121925',
    bg1: '#1a2333',
    bg2: '#2a374d',
    fg0: '#f8fafc',
    fg1: '#e2e8f0',
    muted: '#94a3b8',
    accent: '#00d4ff',
    yellow: '#f59e0b',
    green: '#10b981',
    aqua: '#38bdf8',
    blue: '#60a5fa',
    purple: '#818cf8',
    red: '#f4595e',
  },
  {
    id: 'catppuccin-mocha',
    name: 'Catppuccin Mocha',
    bg0_h: '#11111b',
    bg0: '#1e1e2e',
    bg1: '#313244',
    bg2: '#45475a',
    fg0: '#f5e0dc',
    fg1: '#cdd6f4',
    muted: '#a6adc8',
    accent: '#fab387',
    yellow: '#f9e2af',
    green: '#a6e3a1',
    aqua: '#94e2d5',
    blue: '#89b4fa',
    purple: '#cba6f7',
    red: '#f38ba8',
  },
  {
    id: 'tokyo-night',
    name: 'Tokyo Night',
    bg0_h: '#16161e',
    bg0: '#1a1b26',
    bg1: '#24283b',
    bg2: '#414868',
    fg0: '#dce4ff',
    fg1: '#c0caf5',
    muted: '#7982a9',
    accent: '#ff9e64',
    yellow: '#e0af68',
    green: '#9ece6a',
    aqua: '#73daca',
    blue: '#7aa2f7',
    purple: '#bb9af7',
    red: '#f7768e',
  },
  {
    id: 'nord',
    name: 'Nord',
    bg0_h: '#242933',
    bg0: '#2e3440',
    bg1: '#3b4252',
    bg2: '#4c566a',
    fg0: '#eceff4',
    fg1: '#e5e9f0',
    muted: '#9aa5b8',
    accent: '#d08770',
    yellow: '#ebcb8b',
    green: '#a3be8c',
    aqua: '#8fbcbb',
    blue: '#88c0d0',
    purple: '#b48ead',
    red: '#bf616a',
  },
  {
    id: 'rose-pine',
    name: 'Rosé Pine',
    bg0_h: '#191724',
    bg0: '#1f1d2e',
    bg1: '#26233a',
    bg2: '#403d52',
    fg0: '#f2e9e1',
    fg1: '#e0def4',
    muted: '#908caa',
    accent: '#ea9a97',
    yellow: '#f6c177',
    green: '#9ccfd8',
    aqua: '#56949f',
    blue: '#3e8fb0',
    purple: '#c4a7e7',
    red: '#eb6f92',
  },
];

export function applyWebTheme(theme: SentinelWebTheme): void {
  const root = document.documentElement;
  root.style.setProperty('--bg0-h', theme.bg0_h);
  root.style.setProperty('--bg0', theme.bg0);
  root.style.setProperty('--bg1', theme.bg1);
  root.style.setProperty('--bg2', theme.bg2);
  root.style.setProperty('--fg0', theme.fg0);
  root.style.setProperty('--fg1', theme.fg1);
  root.style.setProperty('--gray', theme.muted);
  root.style.setProperty('--orange', theme.accent);
  root.style.setProperty('--yellow', theme.yellow);
  root.style.setProperty('--green', theme.green);
  root.style.setProperty('--aqua', theme.aqua);
  root.style.setProperty('--blue', theme.blue);
  root.style.setProperty('--purple', theme.purple);
  root.style.setProperty('--red', theme.red);
  localStorage.setItem('sentinel-twin-theme', theme.id);
}

export function loadSavedWebTheme(): SentinelWebTheme {
  const saved = localStorage.getItem('sentinel-twin-theme');
  return SENTINEL_THEMES.find((t) => t.id === saved) || SENTINEL_THEMES[0];
}
