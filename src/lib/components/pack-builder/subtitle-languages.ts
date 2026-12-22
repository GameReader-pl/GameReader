/** Sentinel for "no explicit language — use the entry's default `text`". */
export const DEFAULT_LANGUAGE = "default";

export type SubtitleLanguageOption = { value: string; label: string };

/** Languages offered by both the Audio and Subtitles steps' language pickers. */
export const SUBTITLE_LANGUAGES: SubtitleLanguageOption[] = [
  { value: DEFAULT_LANGUAGE, label: "Domyślny (text)" },
  { value: "pl", label: "Polski (text_pl)" },
  { value: "en", label: "English (text_en)" },
];

/** Maps a picker value to the `SubtitleEntryDto` field that carries it. */
export function subtitleTextKey(language: string): string {
  return language === DEFAULT_LANGUAGE ? "text" : `text_${language}`;
}
