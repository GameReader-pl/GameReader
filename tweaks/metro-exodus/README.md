# Metro Exodus — diagnoza próbek

Sprawdzone przez `gr-ocr` na modelach produkcyjnych, cztery wątki CPU, bez
zmian progów modelu. `preset_probe` stosuje geometrię i filtry presetu.

| Obraz | Wynik po usunięciu nazwy mówcy | Dopasowanie do pliku `.txt` |
| --- | --- | --- |
| `1.png` | Całe zdanie, razem z `Geigera.`; `słysze` zamiast `słyszę` i brak jednej spacji | 98,18% |
| `2.png` | Całe trzy wiersze, zgodne z oczekiwanym tekstem | 100% |

Oba obrazy przechodzą filtr koloru (675 / 992 piksele przy minimum 20),
pas środkowy i próg pewności. Grayscale, grayscale + invert oraz skalowanie
2x nie poprawiły tych próbek. Preset pozostawia obraz kolorowy i włącza
`strip_speaker_prefix`, ponieważ teksty referencyjne nie zawierają nazw mówców.

W sprawdzonej paczce użytkownika (22 769 wpisów, maksymalnie 125 znaków na wpis):

- Zdania Anny z `1.png` nie ma. Najbliższy wpis, `output1 (15730)`, brzmi
  `Dalej nic, Artem? Ten sygnał musi istnieć. Szukaj dalej!` i osiąga tylko
  56,07% podobieństwa. Braku tego wpisu nie naprawi ustawienie OCR.
- `output1 (16282)` zaczyna się jak kwestia z `2.png`, ale kończy na
  `A propos, gdzie się`. Mimo brakującej końcówki dopasowanie wynosi 91,47%,
  powyżej sesyjnego progu 85%; nagranie `.opus` jest obecne w ZIP-ie.
- `subtitles.json` w ZIP-ie jest identyczny z dostarczonym plikiem obok ZIP-a.
  Zmiana pliku obok ZIP-a sama nie poprawi indeksu używanego przez sesję.

To wyniki dla dwóch nieruchomych obrazów, nie test ciągłego przechwytywania gry.
Zmiana presetu w tym katalogu nie zmienia automatycznie zainstalowanej paczki.

## Znikanie „Geigera.” w kolejnych klatkach

Test strumienia ujawnił oddzielny błąd trackera: po pierwszym wysłaniu obu
wierszy zmiana odczytu górnego wiersza (np. `słyszę` → `słysze`) powodowała
wysłanie tylko tego wiersza. Niezmienione `Geigera.` było pomijane jako już
wysłane, nawet gdy OCR nadal je rozpoznawał. Sama poprawność odczytu obrazu
nie wykluczała tego błędu.

Tracker zachowuje teraz widoczny kontekst pierwotnie wysłanej grupy. Testy
`reread_context` i `metro_geigera_survives_rereading_the_upper_row_in_live_inference`
odtwarzają kolejne odczyty z logu bez korzystania z paczki. Nie dopisują wierszy,
których OCR faktycznie nie widzi w danej klatce.

Regresja z rzeczywistym modelem:

```powershell
cargo test -p gr-ocr --features mnn --test metro_exodus_pipeline
```

Diagnostyka, opcjonalnie z indeksem zainstalowanej paczki:

```powershell
cargo run -p gr-ocr --features mnn --example preset_probe -- tweaks/metro-exodus tweaks/metro-exodus/preset.json <subtitles.json>
```
