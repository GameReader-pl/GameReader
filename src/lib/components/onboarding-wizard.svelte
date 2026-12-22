<script lang="ts">
  import BrandMark from "#lib/components/shell/brand-mark.svelte";
  import { onMount, tick } from "svelte";
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import ArrowUp from "@lucide/svelte/icons/arrow-up";
  import Star from "@lucide/svelte/icons/star";
  import Gamepad2 from "@lucide/svelte/icons/gamepad-2";
  import Headphones from "@lucide/svelte/icons/headphones";
  import Library from "@lucide/svelte/icons/library";
  import Scale from "@lucide/svelte/icons/scale";
  import X from "@lucide/svelte/icons/x";
  import { Button } from "#lib/components/ui/button/index.ts";
  import { trapFocus } from "#lib/actions/trap-focus.ts";
  import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";
  import { bumpModal } from "#lib/stores/ui-overlay.svelte.ts";
  import { ROUTES } from "#lib/routes.ts";

  const STORAGE_KEY = "gamereader.onboarding.done";
  const LEGAL_STORAGE_KEY = "gamereader.onboarding.legal";

  type Step = 0 | 1 | 2;

  const STEP_COPY: Record<Step, { title: string; desc: string }> = {
    0: {
      title: "Oświadczenie prawne",
      desc: "Przed pierwszym uruchomieniem musisz zapoznać się z warunkami użytkowania.",
    },
    1: {
      title: "Witaj w GameReader",
      desc: "Cztery krótkie kroki — pokażemy palcem, gdzie kliknąć.",
    },
    2: {
      title: "Wszystko gotowe",
      desc: "Przeszedłeś poradnik. Należy Ci się naklejka.",
    },
  };

  // Step-by-step guide. Each step has a small illustration drawn like the real
  // screen it refers to, with an arrow on the thing to click.
  const GUIDE_STEPS = [
    {
      title: "Otwórz Bibliotekę",
      desc: "Na górnym pasku kliknij „Biblioteka”. Tam są voicepacki do wszystkich gier.",
      // Real screenshot of the app (static/onboarding) and the target's box in %.
      shot: { src: "/onboarding/guide-library-tab.png", aspect: "640 / 240" },
      target: { left: 45.06, top: 0, width: 17.02, height: 17.92 },
      arrow: "below",
    },
    {
      title: "Pobierz lektora",
      desc: "Kliknij okładkę swojej gry, a potem „Pobierz”. Voicepack zainstaluje się sam.",
      shot: { src: "/onboarding/guide-download.png", aspect: "1280 / 360" },
      target: { left: 4.14, top: 48.92, width: 91.72, height: 12.22 },
      arrow: "below",
    },
    {
      title: "Wybierz go w Sesji",
      desc: "Wróć do „Sesja”, kliknij pobrany voicepack na liście i naciśnij „Uruchom sesję”.",
      shot: { src: "/onboarding/guide-start.png", aspect: "640 / 300" },
      target: { left: 45, top: 54.67, width: 30, height: 14.67 },
      arrow: "right",
    },
    {
      title: "Wskaż okno gry i graj",
      desc: "Wybierz okno gry albo ekran. Dalej już tylko słuchasz — dialogi czyta lektor.",
      shot: null,
      target: null,
      arrow: null,
    },
  ] as const;

  let visible = $state(false);
  let step = $state<Step>(0);
  let guideIndex = $state(0);
  let replay = $state(false);
  let legalAccepted = $state(false);
  let legalScrolled = $state(false);
  let legalScrollEl = $state<HTMLDivElement | null>(null);
  let headingEl = $state<HTMLHeadingElement | null>(null);
  let replayRequested = false;
  let lastFocusedStep = -1;

  const copy = $derived(STEP_COPY[step]);
  const showFooter = $derived(step > 0);
  const canAcceptLegal = $derived(legalAccepted && legalScrolled);

  function onLegalScroll() {
    const el = legalScrollEl;
    if (!el) return;
    const threshold = 6;
    legalScrolled = el.scrollTop + el.clientHeight >= el.scrollHeight - threshold;
  }

  const LEGAL_NOTICE = `DOKUMENTACJA PRAWNO-TECHNICZNA

OŚWIADCZENIE O WYŁĄCZENIU ODPOWIEDZIALNOŚCI CYWILNEJ I RYZYKU TECHNICZNYM
Wymagane obligatoryjne zapoznanie przed inicjalnym uruchomieniem oprogramowania

Zważywszy, że oprogramowanie „GameReader” stanowi projekt o publicznie dostępnym kodzie źródłowym, udostępniany bezpłatnie do użytku niekomercyjnego na licencji PolyForm Noncommercial 1.0.0, niniejszym sporządza się niniejsze Oświadczenie w celu jednoznacznego określenia granic odpowiedzialności prawnej twórców oraz ryzyk spoczywających bezpośrednio na użytkowniku końcowym.

§ 1. STATUS PRAWNY I STAN OPROGRAMOWANIA
1. Oprogramowanie GameReader (zwane dalej „Programem”) udostępniane jest w stanie, w jakim się znajduje („as is"). Głównym założeniem dystrybucji publicznej jest jawność kodu źródłowego oraz brak jakichkolwiek opłat z tytułu jego użytkowania w celach niekomercyjnych.
2. Twórcy, programiści oraz podmioty utrzymujące repozytorium kodu nie udzielają żadnych gwarancji – ani wyraźnych, ani dorozumianych – w zakresie prawidłowości działania Programu, jego bezbłędności, stabilności, a także przydatności do jakichkolwiek celów zamierzonych przez użytkownika.

§ 2. SPECYFIKACJA METOD TECHNOLOGICZNYCH
Użytkownik przyjmuje do wiadomości i w pełni akceptuje fakt, iż Program w celu realizacji swoich funkcji technicznych (w tym automatycznej agregacji danych wizualnych) wykorzystuje metody operacyjne o wysokim stopniu ingerencji w środowisko uruchomieniowe, polegające na:
• Analizie optycznej (OCR): Ciągłym, zautomatyzowanym skanowaniu oraz przetwarzaniu zawartości ekranu (obszaru roboczego) w celu ekstrakcji znaków tekstowych bezpośrednio z interfejsu graficznego uruchomionych procesów.
• Przechwytywaniu wywołań systemowych (tzw. Hooking / Injection): Technicznej modyfikacji strumienia wykonawczego, wstrzykiwaniu kodu lub podpinaniu się pod procesy systemowe oraz procesy oprogramowania stron trzecich (w szczególności gier komputerowych) w celu bezpośredniej ekstrakcji generowanych komunikatów.

§ 3. RYZYKO SANKCJI I BLOKAD KONT (KLAUZULA ANTI-CHEAT)
1. Użytkownik oświadcza, że jest w pełni świadomy, iż współczesne oprogramowanie rozrywkowe (gry wideo, w szczególności gry wieloosobowe typu online) chronione jest przez zautomatyzowane systemy bezpieczeństwa i wykrywania modyfikacji (tzw. systemy anti-cheat, w tym m.in. Vanguard, Easy Anti-Cheat, BattlEye, Ricochet i pokrewne).
2. Z uwagi na jawną strukturę kodu źródłowego Programu oraz specyfikę metod opisanych w § 2 (użycie hooków oraz mechanizmów injection), systemy anti-cheat mogą w sposób zautomatyzowany sklasyfikować działanie Programu jako niedozwoloną ingerencję, naruszenie warunków licencyjnych gry (ToS / EULA producenta gry) lub oprogramowanie wspomagające (cheat).

§ 4. CAŁKOWITE WYŁĄCZENIE ODPOWIEDZIALNOŚCI (UŻYTEK NA WŁASNE RYZYKO)
Użytkownik uruchamia i eksploatuje Program wyłącznie na własną odpowiedzialność i na własne ryzyko (proprio periculo). Twórcy, współautorzy oraz dystrybutorzy kodu źródłowego nie ponoszą żadnej odpowiedzialności cywilnej, karnej ani odszkodowawczej za jakiekolwiek skutki wywołane działaniem Programu. Wyłączenie to obejmuje w szczególności: nałożenie stałych bądź czasowych blokad kont użytkownika (bany), zawieszenie profili w usługach stron trzecich, bezpowrotną utratę dóbr cyfrowych, walut wirtualnych oraz przedmiotów w grach, a także wszelkie inne sankcje dyscyplinarne nałożone przez wydawców gier.

§ 5. BRAK ZOBOWIĄZAŃ DO ZACHOWANIA NIEWYKRYWALNOŚCI
Twórcy Programu nie zobowiązują się do modyfikowania kodu w celu omijania systemów zabezpieczeń stron trzecich ani do zapewnienia jakiejkolwiek formy niewykrywalności Programu. Każda aktualizacja oprogramowania zewnętrznego (gry wideo) może natychmiastowo doprowadzić do wykrycia Programu, co stanowi naturalne ryzyko techniczne, które użytkownik w całości przyjmuje na siebie.

Zgoda i Aktywacja: Wybór opcji „Akceptuję i Uruchom” podczas pierwszego włączenia aplikacji stanowi prawnie wiążące oświadczenie wiedzy i woli. Użytkownik potwierdza, że zapoznał się z powyższymi rygorami prawnotechnicznymi, rozumie mechanizmy działania hooków oraz OCR i zrzeka się wszelkich roszczeń w stosunku do twórców projektu.`;

  function persistLegalConsent() {
    try {
      localStorage.setItem(LEGAL_STORAGE_KEY, "1");
    } catch {
      /* storage unavailable — do not block first run */
    }
  }

  function persistCompletion() {
    persistLegalConsent();
    try {
      localStorage.setItem(STORAGE_KEY, "1");
    } catch {
      /* storage unavailable — do not block first run */
    }
  }

  function openFirstRun(start: Step) {
    replay = false;
    step = start;
    guideIndex = 0;
    legalAccepted = false;
    legalScrolled = false;
    visible = true;
  }

  function openReplay() {
    replay = true;
    step = 1;
    guideIndex = 0;
    legalAccepted = false;
    legalScrolled = false;
    visible = true;
  }

  function acceptLegal() {
    if (!canAcceptLegal) return;
    persistLegalConsent();
    step = 1;
    guideIndex = 0;
  }

  function nextGuide() {
    if (guideIndex < GUIDE_STEPS.length - 1) guideIndex += 1;
    else step = 2;
  }

  function previousGuide() {
    if (step === 2) {
      step = 1;
      guideIndex = GUIDE_STEPS.length - 1;
    } else if (guideIndex > 0) {
      guideIndex -= 1;
    }
  }

  function finish() {
    if (!replay) persistCompletion();
    visible = false;
  }

  async function closeApp() {
    if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        await getCurrentWindow().close();
      } catch {
        window.close();
      }
    } else {
      window.close();
    }
  }

  function onDialogKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || !replay) return;
    event.preventDefault();
    finish();
  }

  // A visible wizard owns the modal layer for its whole lifetime. This both
  // blocks conflicting global shortcuts (the command palette) and lets other
  // modal surfaces know they cannot open above the mandatory first run.
  $effect(() => {
    if (!visible) return;
    bumpModal(1);
    return () => bumpModal(-1);
  });

  $effect(() => {
    if (!onboardingStore.consume()) return;
    // Replay must never displace a first run that is still in progress: the
    // user has to finish consent and the guide before revisiting it.
    if (visible) return;
    replayRequested = true;
    openReplay();
  });

  $effect(() => {
    if (!visible) {
      lastFocusedStep = -1;
      return;
    }
    if (step === lastFocusedStep) return;
    lastFocusedStep = step;
    void tick().then(() => headingEl?.focus());
  });

  onMount(() => {
    if (replayRequested) return;
    let completed = false;
    let legalAcceptedBefore = false;
    try {
      completed = localStorage.getItem(STORAGE_KEY) === "1";
      legalAcceptedBefore = localStorage.getItem(LEGAL_STORAGE_KEY) === "1";
    } catch {
      return;
    }
    if (completed) return;
    openFirstRun(legalAcceptedBefore ? 1 : 0);
  });
</script>

{#if visible}
  <div
    class="bg-background fixed inset-0 z-10000 overflow-y-auto p-4 sm:p-6"
    role="dialog"
    aria-modal="true"
    aria-labelledby="onboarding-title"
    aria-describedby="onboarding-description"
    tabindex="-1"
    use:trapFocus={{ initialFocus: "container" }}
    onkeydown={onDialogKeydown}
  >
    <div class="relative mx-auto flex min-h-full w-full max-w-2xl flex-col justify-center py-4">
      {#if replay}
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="Zamknij przewodnik"
          class="absolute top-0 right-0 z-10"
          onclick={finish}
        >
          <X class="size-4" />
        </Button>
      {/if}

      <header class="flex flex-col items-center gap-4 pb-6 text-center">
        <BrandMark size={56} />
        <div class="flex flex-col items-center gap-1.5">
          <span class="text-xs font-medium text-foreground-subtle">
            {step === 0 ? "Wymagana zgoda" : replay ? "Powtórka przewodnika" : "Szybki start"}
          </span>
          <!-- SvelteKit's router reset moves focus to <body> after the initial
               navigation; marking the dialog heading keeps first-run focus
               inside the modal without waiting on a timing hack. -->
          <!-- svelte-ignore a11y_autofocus -->
          <h1
            bind:this={headingEl}
            id="onboarding-title"
            tabindex="-1"
            autofocus
            class="text-foreground text-2xl font-semibold tracking-tight outline-none"
          >
            {copy.title}
          </h1>
          <p id="onboarding-description" class="text-foreground-muted max-w-md text-sm">
            {copy.desc}
          </p>
        </div>
      </header>

      <div class="border-border bg-card flex flex-col gap-5 rounded-lg border p-5 sm:p-6">
        {#if step === 0}
          <div class="flex max-h-[min(62vh,40rem)] flex-col gap-4">
            <div class="flex items-start gap-3">
              <span
                class="bg-surface text-foreground-muted flex h-10 w-10 shrink-0 items-center justify-center rounded-xl"
                aria-hidden="true"
              >
                <Scale class="size-5" />
              </span>
              <div class="min-w-0">
                <span class="text-foreground text-sm font-medium"
                  >Oświadczenie prawno-techniczne</span
                >
                <p class="text-foreground-muted text-xs">
                  Zapoznaj się z pełnym dokumentem przed kontynuowaniem.
                </p>
              </div>
            </div>

            <!-- The scrollable consent text must be keyboard-reachable so it can be read without a mouse. -->
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div
              bind:this={legalScrollEl}
              onscroll={onLegalScroll}
              tabindex="0"
              role="region"
              aria-label="Treść oświadczenia prawno-technicznego"
              class="border-border bg-background focus-visible:ring-ring/50 flex-1 overflow-y-auto overscroll-contain rounded-xl border p-4 text-xs leading-relaxed focus-visible:ring-2 focus-visible:outline-none"
            >
              {#each LEGAL_NOTICE.split("\n") as line, i (i)}
                {#if line.startsWith("§")}
                  <p class="text-foreground mt-3 font-semibold">{line}</p>
                {:else if line.trim() === ""}
                  <div class="h-2"></div>
                {:else}
                  <p class="text-foreground-muted">{line}</p>
                {/if}
              {/each}
            </div>

            <div class="flex flex-col gap-2">
              <p
                class="text-xs {legalScrolled ? 'text-success' : 'text-foreground-subtle'}"
                role="status"
              >
                {#if legalScrolled}
                  Przeczytałeś(-aś) całość — możesz zaakceptować oświadczenie.
                {:else}
                  Przewiń treść do końca, aby odblokować zgodę.
                {/if}
              </p>

              <label
                class="flex cursor-pointer items-start gap-3 {legalScrolled
                  ? ''
                  : 'pointer-events-none opacity-60'}"
              >
                <input
                  type="checkbox"
                  class="accent-accent mt-0.5 h-4 w-4 shrink-0"
                  bind:checked={legalAccepted}
                  disabled={!legalScrolled}
                />
                <span class="text-foreground-muted text-xs">
                  Zapoznałem(-am) się z powyższym oświadczeniem i akceptuję jego treść.
                </span>
              </label>
            </div>

            <div class="flex flex-col-reverse gap-3 pt-1 sm:flex-row">
              <Button variant="outline" size="sm" onclick={closeApp} class="flex-1 gap-1">
                Nie akceptuję — zamykam
              </Button>
              <Button
                size="sm"
                onclick={acceptLegal}
                disabled={!canAcceptLegal}
                class="flex-1 gap-1"
              >
                Akceptuję i uruchamiam
                <ArrowRight class="size-4" />
              </Button>
            </div>
          </div>
        {:else if step === 1}
          {@const guide = GUIDE_STEPS[guideIndex]}
          <section class="flex flex-col gap-5" aria-label="Poradnik krok po kroku">
            <div class="flex items-center justify-between gap-3">
              <span class="text-foreground-muted text-sm font-medium">
                Krok {guideIndex + 1} z {GUIDE_STEPS.length}
              </span>
              <ol class="flex gap-1.5" aria-hidden="true">
                {#each GUIDE_STEPS as dot, i (dot.title)}
                  <li
                    class="h-1.5 w-6 rounded-full {i <= guideIndex
                      ? 'bg-accent'
                      : 'bg-border-strong'}"
                  ></li>
                {/each}
              </ol>
            </div>

            <!-- A real screenshot of the app with the thing to click ringed and pointed at. -->
            {#if guide.shot && guide.target}
              {@const t = guide.target}
              <div
                class="border-border relative w-full overflow-hidden rounded-lg border"
                style="aspect-ratio: {guide.shot.aspect};"
                aria-hidden="true"
              >
                <img
                  src={guide.shot.src}
                  alt=""
                  draggable="false"
                  class="absolute inset-0 h-full w-full object-cover"
                />
                <div class="absolute inset-0 bg-black/45"></div>
                <span
                  class="ring-accent absolute rounded ring-4 motion-safe:animate-pulse"
                  style="left: {t.left}%; top: {t.top}%; width: {t.width}%; height: {t.height}%; box-shadow: 0 0 0 9999px rgb(0 0 0 / 0);"
                ></span>
                <span
                  class="absolute overflow-hidden rounded"
                  style="left: {t.left}%; top: {t.top}%; width: {t.width}%; height: {t.height}%; background-image: url({guide
                    .shot.src}); background-size: {10000 / t.width}% {10000 /
                    t.height}%; background-position: {(t.left / (100 - t.width)) *
                    100}% {t.height >= 100 ? 0 : (t.top / (100 - t.height)) * 100}%;"
                ></span>
                {#if guide.arrow === "below"}
                  <ArrowUp
                    class="text-accent absolute size-9 drop-shadow motion-safe:animate-bounce"
                    style="left: calc({t.left + t.width / 2}% - 1.125rem); top: calc({t.top +
                      t.height}% + 0.5rem);"
                  />
                {:else}
                  <ArrowLeft
                    class="text-accent absolute size-9 drop-shadow motion-safe:animate-pulse"
                    style="left: calc({t.left + t.width}% + 0.75rem); top: calc({t.top +
                      t.height / 2}% - 1.125rem);"
                  />
                {/if}
              </div>
            {:else}
              <!-- Drawn, not a screenshot: the real picker would show the user's desktop. -->
              <div
                class="bg-background border-border flex items-center justify-center gap-6 rounded-lg border px-6 py-6"
                aria-hidden="true"
              >
                <div
                  class="bg-surface border-border-strong w-72 rounded-lg border p-3 shadow-elevated"
                >
                  <p class="text-foreground mb-2.5 text-xs font-semibold">Wybierz okno gry</p>
                  <div class="grid grid-cols-3 gap-2">
                    {#each ["Pulpit", "Twoja gra", "Przeglądarka"] as label (label)}
                      {@const picked = label === "Twoja gra"}
                      <div class="relative flex flex-col gap-1">
                        <span
                          class={picked
                            ? "bg-accent/25 ring-accent h-12 rounded ring-2 motion-safe:animate-pulse"
                            : "bg-surface-hover border-border h-12 rounded border"}
                        ></span>
                        <span
                          class={picked
                            ? "text-foreground truncate text-[11px] font-semibold"
                            : "text-foreground-subtle truncate text-[11px]"}>{label}</span
                        >
                        {#if picked}
                          <ArrowUp
                            class="text-accent absolute top-full left-1/2 mt-4 size-7 -translate-x-1/2 motion-safe:animate-bounce"
                          />
                        {/if}
                      </div>
                    {/each}
                  </div>
                </div>
                <ArrowRight class="text-foreground-subtle size-6 shrink-0" />
                <div class="flex flex-col items-center gap-1.5">
                  <Headphones class="text-accent size-12" />
                  <span class="text-foreground-muted text-xs font-medium">Lektor czyta</span>
                </div>
              </div>
            {/if}

            <div class="flex flex-col gap-1.5">
              <h2 class="text-foreground text-lg font-semibold">{guide.title}</h2>
              <p class="text-foreground-muted text-sm leading-relaxed">{guide.desc}</p>
              {#if guideIndex === 1}
                <p class="text-foreground-muted text-sm">
                  Masz już plik ZIP? W zakładce Sesja otwórz menu ⋯ nad listą paczek i wybierz
                  „Importuj paczkę ZIP”.
                </p>
              {/if}
            </div>
          </section>
        {:else}
          <div class="flex flex-col items-center gap-5 py-2 text-center">
            <!-- The reward: a die-cut sticker, slightly tilted, like a real one. -->
            <div
              class="bg-accent relative flex size-36 -rotate-6 flex-col items-center justify-center rounded-full border-4 border-white text-white shadow-elevated"
              role="img"
              aria-label="Naklejka dzielnego gracza"
            >
              <Gamepad2 class="size-10" aria-hidden="true" />
              <span class="mt-1 text-[11px] font-semibold tracking-wide">NAKLEJKA</span>
              <span class="text-base leading-tight font-bold">Dzielny gracz</span>
              <Star
                class="absolute -top-1 -right-1 size-8 fill-yellow-300 text-yellow-300"
                aria-hidden="true"
              />
            </div>
            <div class="flex max-w-sm flex-col gap-1.5">
              <p class="text-foreground text-base font-semibold">
                Zdobyłeś naklejkę dzielnego gracza!
              </p>
              <p class="text-foreground-muted text-sm leading-relaxed">
                Teraz pobierz pierwszego lektora z Biblioteki i odpal grę.
              </p>
              <p class="text-foreground-subtle text-sm">
                Ten poradnik możesz uruchomić ponownie w Informacjach.
              </p>
            </div>
          </div>
        {/if}
      </div>

      {#if showFooter}
        <div class="flex flex-wrap items-center justify-between gap-3 pt-6">
          {#if step === 2 || guideIndex > 0}
            <Button variant="ghost" size="sm" onclick={previousGuide}>Wstecz</Button>
          {:else}
            <span></span>
          {/if}

          <div class="ml-auto flex flex-wrap items-center justify-end gap-2">
            {#if step === 2}
              <Button variant="outline" size="sm" onclick={finish}>Zamknij</Button>
              <Button href={ROUTES.library} size="sm" onclick={finish} class="gap-1.5">
                <Library class="size-4" />
                Otwórz Bibliotekę
                <ArrowRight class="size-4" />
              </Button>
            {:else}
              <Button size="sm" onclick={nextGuide} class="gap-1">
                Dalej
                <ArrowRight class="size-4" />
              </Button>
            {/if}
          </div>
        </div>
      {/if}
    </div>
  </div>
{/if}
