export const ROUTES = {
  library: "/library",
  libraryInstalled: "/library/installed",
  libraryAvailable: "/library/available",
  libraryFilterInstalled: "/library?filter=installed",
  libraryPackSettings: (id: string) => `/library/${id}/settings`,
  libraryPackSettingsSound: (id: string) => `/library/${id}/settings/sound`,
  libraryPackSettingsRoi: (id: string) => `/library/${id}/settings/roi`,
  libraryPackSettingsOcrQuality: (id: string) => `/library/${id}/settings/ocr-quality`,
  libraryPackSettingsOcrPerformance: (id: string) => `/library/${id}/settings/ocr-performance`,
  libraryPackSettingsOcrMatch: (id: string) => `/library/${id}/settings/ocr-match`,
  libraryPackSettingsHook: (id: string) => `/library/${id}/settings/hook`,
  libraryPackRoi: (id: string) => `/library/${id}/roi`,

  session: "/session",
  sessionImport: "/session?import=1",

  repositories: "/settings/repositories",
  repositoriesAdd: "/settings/repositories?add=1",

  settings: "/settings",
  settingsSystem: "/settings/system",
  settingsSound: "/settings/sound",
  settingsOverlay: "/settings/overlay",
  settingsShortcuts: "/settings/shortcuts",
  settingsDeveloper: "/settings/developer",
  settingsLibrary: "/settings/library",

  developer: "/developer",
  developerPackBuilder: "/developer/pack-builder",
  developerIndexGenerator: "/developer/index-generator",
  developerPresetEditor: "/developer/preset-editor",
  developerLiveOcr: "/developer/live-ocr",

  info: "/info",
} as const;
