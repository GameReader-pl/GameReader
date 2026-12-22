<script lang="ts">
  import BrandMark from "#lib/components/shell/brand-mark.svelte";
  import Globe from "@lucide/svelte/icons/globe";
  import Coffee from "@lucide/svelte/icons/coffee";
  import Mail from "@lucide/svelte/icons/mail";
  import Play from "@lucide/svelte/icons/play";
  import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import Scale from "@lucide/svelte/icons/scale";
  import BookOpenCheck from "@lucide/svelte/icons/book-open-check";
  import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import { onboardingStore } from "#lib/stores/onboarding.svelte.ts";

  type Dev = {
    name: string;
    handle: string;
    role: string;
    avatar?: string;
    url?: string;
  };

  type SocialLink = {
    name: string;
    description: string;
    href: string;
    handle: string;
    Icon?: typeof Play;
    logo?: string;
  };

  const devs: Dev[] = [
    {
      name: "Fifizkonopii",
      handle: "Filip Frontczak",
      role: "Twórca — koncepcja, projekt, kod",
      avatar: "/fifi.jpg",
      url: "https://github.com/fifizkonopii",
    },
    {
      name: "vux",
      handle: "Oskar",
      role: "Współtwórca — kod, architektura",
      avatar: "/vux.jpg",
      url: "https://github.com/vux1337",
    },
  ];

  const socials: SocialLink[] = [
    {
      name: "Discord",
      description: "Dołącz do społeczności.",
      href: "https://discord.gg/ht9dfanaRE",
      handle: "discord.gg/ht9dfanaRE",
      logo: "/discord-logo.svg",
    },
    {
      name: "YouTube",
      description: "Poradniki i devlogi.",
      href: "https://www.youtube.com/@GameReader-Lektor",
      handle: "@GameReader-Lektor",
      logo: "/youtube-logo.svg",
    },
    {
      name: "TikTok",
      description: "Krótkie klipy.",
      href: "https://www.tiktok.com/@gamereader.pl",
      handle: "@gamereader.pl",
      logo: "/tiktok-logo.svg",
    },
    {
      name: "GitHub",
      description: "Kod źródłowy.",
      href: "https://github.com/GameReader-pl/GameReader",
      handle: "github.com/GameReader-pl/GameReader",
      logo: "/github-logo.svg",
    },
    {
      name: "Strona",
      description: "Oficjalna strona projektu.",
      href: "https://gamereader.pl",
      handle: "gamereader.pl",
      Icon: Globe,
    },
    {
      name: "Wesprzyj nas",
      description: "Postaw nam kawę.",
      href: "https://buycoffee.to/gamereader",
      handle: "buycoffee.to/gamereader",
      Icon: Coffee,
    },
  ];

  const email = "gamereader.pl@gmail.com";

  let legalOpen = $state(false);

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
Twórcy Programu nie zobowiązują się do modyfikowania kodu w celu omijania systemów zabezpieczeń stron trzecich ani do zapewnienia jakiejkolwiek formy niewykrywalności Programu. Każda aktualizacja oprogramowania zewnętrznego (gry wideo) może natychmiastowo doprowadzić do wykrycia Programu, co stanowi naturalne ryzyko techniczne, które użytkownik w całości przyjmuje na siebie.`;

  function initials(name: string): string {
    return name
      .split(/[^a-zA-Z0-9]+/)
      .filter(Boolean)
      .map((w) => w[0]?.toUpperCase() ?? "")
      .slice(0, 2)
      .join("");
  }

  // Every developer card shares one accent gradient; kept as a named constant
  // so the two places that paint it can't drift apart.
</script>

<svelte:head>
  <title>Informacje · GameReader 2.0</title>
</svelte:head>

<div class="mx-auto flex max-w-3xl flex-col gap-10 p-6 lg:p-8">
  <header class="flex items-center gap-6">
    <BrandMark size={56} />
    <div class="flex flex-col gap-2">
      <h1 class="text-display-xl text-foreground">O programie</h1>
      <p class="text-foreground-muted text-sm leading-relaxed">
        GameReader to nie tylko filmowe doświadczenie, ale także wsparcie dla osób z
        niepełnosprawnościami oraz osób starszych, dla których czytanie napisów dialogowych stanowi
        duże utrudnienie.
      </p>
    </div>
  </header>

  <section class="flex flex-col gap-3">
    <h2 class="text-foreground text-sm font-semibold">Twórcy</h2>
    <ul class="border-border bg-card flex flex-col rounded-lg border">
      {#each devs as dev (dev.handle)}
        <li class="border-border border-t first:border-t-0">
          <a
            href={dev.url}
            target="_blank"
            rel="noreferrer"
            class="hover:bg-surface/60 group flex items-center gap-4 px-4 py-3 transition-colors"
          >
            {#if dev.avatar}
              <img src={dev.avatar} alt={dev.name} class="size-10 shrink-0 rounded object-cover" />
            {:else}
              <span
                class="bg-surface text-foreground flex size-10 shrink-0 items-center justify-center rounded text-sm font-bold"
              >
                {initials(dev.name)}
              </span>
            {/if}
            <div class="flex min-w-0 flex-1 flex-col">
              <span class="text-foreground text-sm font-semibold">
                {dev.name}
                <span class="text-foreground-subtle ml-1.5 font-mono text-xs font-normal">
                  {dev.handle}
                </span>
              </span>
              <span class="text-foreground-muted text-xs">{dev.role}</span>
            </div>
            <span
              class="text-foreground-subtle group-hover:text-foreground inline-flex items-center gap-1 text-xs transition-colors"
            >
              Profil
              <ExternalLink class="size-3" />
            </span>
          </a>
        </li>
      {/each}
    </ul>
  </section>

  <section class="flex flex-col gap-3">
    <h2 class="text-foreground text-sm font-semibold">Społeczność</h2>
    <div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
      {#each socials as link (link.href)}
        <a
          href={link.href}
          target="_blank"
          rel="noreferrer"
          class="group border-border bg-card hover:bg-surface hover:border-border-strong relative flex aspect-[4/3] flex-col items-center justify-center gap-3 overflow-hidden rounded-lg border p-4 transition-colors"
        >
          {#if link.logo}
            <img
              src={link.logo}
              alt=""
              class="size-12 [filter:brightness(0)_saturate(100%)_invert(31%)_sepia(85%)_saturate(1350%)_hue-rotate(235deg)_brightness(96%)_contrast(101%)] transition-transform group-hover:scale-110"
            />
          {:else if link.Icon}
            <link.Icon class="text-accent size-12 transition-transform group-hover:scale-110" />
          {/if}
          <div class="flex min-w-0 max-w-full flex-col items-center text-center">
            <span class="text-foreground text-sm font-semibold">{link.name}</span>
            <span class="text-foreground-muted max-w-full truncate text-xs">{link.handle}</span>
          </div>
          <ArrowUpRight
            class="text-foreground-subtle group-hover:text-accent absolute top-3 right-3 size-4 transition-colors"
          />
        </a>
      {/each}
    </div>
  </section>

  <section class="flex flex-col gap-3">
    <h2 class="text-foreground text-sm font-semibold">Dokumentacja</h2>
    <div class="border-border bg-card flex flex-col rounded-lg border">
      <button
        type="button"
        class="hover:bg-surface/60 group flex w-full items-center justify-between gap-4 px-4 py-3 text-left transition-colors"
        onclick={() => onboardingStore.show()}
      >
        <div class="flex items-center gap-3">
          <BookOpenCheck class="text-foreground-muted size-5 shrink-0" />
          <div class="flex min-w-0 flex-col">
            <span class="text-foreground text-sm font-medium">Przewodnik po aplikacji</span>
            <span class="text-foreground-muted text-xs">
              Obejrzyj ponownie szybki start: Biblioteka, sesja, gra.
            </span>
          </div>
        </div>
        <span
          class="text-foreground-subtle group-hover:text-foreground inline-flex shrink-0 items-center gap-1.5 text-xs transition-colors"
        >
          Uruchom
          <RotateCcw class="size-3.5" />
        </span>
      </button>

      <button
        type="button"
        class="border-border hover:bg-surface/60 group flex w-full items-center justify-between gap-4 border-t px-4 py-3 text-left transition-colors"
        onclick={() => (legalOpen = !legalOpen)}
      >
        <div class="flex items-center gap-3">
          <Scale class="text-foreground-muted size-5 shrink-0" />
          <div class="flex min-w-0 flex-col">
            <span class="text-foreground text-sm font-medium">Oświadczenie prawno-techniczne</span>
            <span class="text-foreground-muted text-xs"
              >Kliknij, aby przeczytać pełny dokument.</span
            >
          </div>
        </div>
        {#if legalOpen}
          <ChevronUp class="text-foreground-subtle size-4" />
        {:else}
          <ChevronDown class="text-foreground-subtle size-4" />
        {/if}
      </button>

      {#if legalOpen}
        <div
          class="border-border max-h-[50vh] overflow-y-auto border-t px-4 py-4 text-xs leading-relaxed"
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
      {/if}
    </div>
  </section>

  <section class="flex flex-col gap-3">
    <h2 class="text-foreground text-sm font-semibold">Kontakt</h2>
    <a
      href="mailto:{email}"
      class="border-border bg-card hover:bg-surface/60 group flex items-center justify-between gap-4 rounded-lg border px-4 py-3 transition-colors"
    >
      <div class="flex items-center gap-3">
        <Mail class="text-foreground-muted size-5 shrink-0" />
        <div class="flex min-w-0 flex-col">
          <span class="text-foreground text-sm font-medium">E‑mail</span>
          <span class="text-foreground-muted font-mono text-xs">{email}</span>
        </div>
      </div>
      <ArrowUpRight
        class="text-foreground-subtle group-hover:text-foreground size-4 transition-colors"
      />
    </a>
  </section>

  <footer class="text-foreground-subtle flex flex-col items-center gap-1 pt-4 text-center text-xs">
    <span>GameReader v2.0.0 · PolyForm Noncommercial · {new Date().getFullYear()}</span>
    <span>Stworzone dla graczy, przez graczy.</span>
  </footer>
</div>
