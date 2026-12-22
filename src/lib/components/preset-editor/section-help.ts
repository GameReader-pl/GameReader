// What each section does and when an author needs it. Both are one plain
// sentence shown above the controls; `details` sits behind the `?`.
export type SectionHelp = { title: string; what: string; when: string; details: string };

export const MASK_HELP: SectionHelp = {
  title: "Maska kolorów",
  what: "Pomija obraz, na którym nie widać szukanych kolorów.",
  when: "Użyj, gdy aplikacja czyta coś, choć na ekranie nie ma napisów.",
  details:
    "Aplikacja odczytuje tekst tylko wtedy, gdy w obszarze jest dość pikseli w szukanych kolorach. Dzięki temu mniej obciąża też procesor podczas gry.",
};

export const APPEARANCE_HELP: SectionHelp = {
  title: "Filtr wyglądu",
  what: "Pomija linie o innym kolorze lub rozmiarze liter niż napisy.",
  when: "Użyj, gdy w ramce pojawiają się szyldy lub tablice rejestracyjne.",
  details:
    "Aplikacja porównuje każdą linię z zapamiętanymi napisami. Rozmiar liczy względem ramki, więc filtr działa w każdej rozdzielczości, z HDR i bez.",
};

export const CENTER_HELP: SectionHelp = {
  title: "Filtr położenia",
  what: "Zostawia linie, które choć częściowo leżą w zaznaczonym pasie.",
  when: "Użyj, gdy napisy są na środku, a zbędny tekst po bokach.",
  details:
    "Pas widać na zrzucie jako jaśniejszą część ramki. Linia zostaje, gdy dotyka pasa w dowolnym miejscu, więc pas nie musi obejmować całego napisu.",
};

export const MULTI_LINE_HELP: SectionHelp = {
  title: "Osobne kwestie",
  what: "Dopasowuje nagranie osobno do każdej kwestii na ekranie.",
  when: "Użyj, gdy gra pokazuje naraz wypowiedzi kilku osób.",
  details:
    "Bez tej opcji aplikacja łączy wszystkie linie w ramce w jeden napis. Dwie linie jednej wypowiedzi nadal są łączone.",
};
