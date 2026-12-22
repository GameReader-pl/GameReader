<script lang="ts">
  import { page } from "$app/state";
  import Bookmark from "@lucide/svelte/icons/bookmark";
  import FileJson from "@lucide/svelte/icons/file-json";
  import ScanText from "@lucide/svelte/icons/scan-text";
  import Package from "@lucide/svelte/icons/package";
  import SectionTopNav from "#lib/components/shell/section-top-nav.svelte";
  import { ROUTES } from "#lib/routes.ts";

  let { children } = $props();

  const pathname = $derived(page.url?.pathname ?? "");

  const items = [
    {
      href: ROUTES.developerPackBuilder,
      label: "Generator voicepacka",
      icon: Package,
      hint: "Wizard: walidacja + budowa + index.json",
    },
    {
      href: ROUTES.developerPresetEditor,
      label: "Edytor presetów",
      icon: Bookmark,
      hint: "Pipeline OCR + ROI",
    },
    {
      href: ROUTES.developerLiveOcr,
      label: "Podgląd OCR",
      icon: ScanText,
      hint: "MNN na żywo dla ROI",
    },
    {
      href: ROUTES.developerIndexGenerator,
      label: "Generator indeksu",
      icon: FileJson,
      hint: "Wpis index.json z gotowego voicepacka .zip",
    },
  ];
</script>

<SectionTopNav {items} currentPath={pathname} />
<div class="min-w-0 flex-1 overflow-y-auto">
  {@render children?.()}
</div>
