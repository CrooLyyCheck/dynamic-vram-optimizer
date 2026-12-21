# Przekazanie pracy · 0.4.0

Źródła 0.4.0 są samodzielnym projektem Cargo. Historia prac nad 0.3.x jest w `HANDOFF-0.3.0.md`. Aplikacja używa własnego arkusza GTK CSS i natywnych kontrolek, a w procesie nie uruchamia przeglądarki ani WebKit.

- `src/watcher.rs` i moduły `src/watcher/` prowadzą wykrywanie, pomiary, przygotowanie, reguły i odzyskiwanie usług. Zmiany dla GTK obejmują dostęp do typów widoków oraz zdarzenia aktualizacji i powiadomień. Worker i algorytmy działania reguł pochodzą z 0.3.2.
- `src/main.rs` wiąże cykl życia `gtk::Application`, zasobnik StatusNotifierItem, powiadomienia i zadania blokujące watchera. Zamknięcie okna wyłącza aktualizacje panelu i zwalnia GTK. Powiadomienia pochodzą z nowych zdarzeń watchera.
- `src/ui/` zawiera Zasoby, Reguły, Usługi i zdarzenia, Ustawienia i O aplikacji. Elementy telemetrii z długich list są wiązane przez GTK na żądanie. Model zachowuje obiekty niezmienionych wierszy między próbkami.
- `src/preferences.rs` odczytuje poprzedni format WebKit w trybie SQLite tylko do odczytu i zachowuje wpis autostartu. `src/launcher.rs` obsługuje dotychczasowe gniazdo oraz komendy Lutris i Steam.
- `packaging/` buduje przenośny AppImage na Ubuntu 24.04. Na hostach z GTK ≥4.24 może użyć całego systemowego stosu GTK. Dołączony GTK 4.14 jest dostępny niezależnie od instalacji GTK na hoście.
- `tests/` zawiera dotychczasowe testy integracyjne przeniesione z `dvo-build`. Przypadek Steam startuje dwa odizolowane procesy testowe zamiast czekać na uruchomiony egzemplarz CS2. Test migracji wersji 3 może odczytać kopię rzeczywistej konfiguracji przez `DVO_QA_SETTINGS`, bez logowania jej zawartości.

Testy wydania wykonano w prywatnych katalogach XDG i na oddzielnych instancjach. Testy automatycznego zatrzymywania i przywracania usług korzystały z mocka systemctl. Szczegóły pomiarów oraz różnice względem kryteriów są w raporcie wydania.

## 0.5.2 · niezależne presety

- **Model.** `watcher::PresetRules` (próg sugestii w tle, reguły procesów, reguły usług) należy do jednego presetu. Presety wbudowane trzymają zmiany w `Settings::builtin_presets` (klucz: id presetu). Brak wpisu oznacza wartości domyślne z kodu, czyli `builtin()` i `DEFAULT_RULES`. Presety własne mają `PresetRules` spłaszczone w `CustomPreset`. Dostęp tylko przez `rules()`, `rules_of(id)`, `rules_mut()` (wyłącznie wybrany preset), `clone_preset()` (głęboka kopia z dowolnego presetu) i `reset_builtin()`.
- **Wspólne.** `exceptions` (ochrona) są globalne. Globalne są też: monitorowanie, interwał, limit przygotowania, alert VRAM, sugestie VIP, zgoda launcherów (UI w **Ustawieniach**), lista priorytetowa, wykrywanie i wykluczenia (UI w **Regułach**, oznaczone jako wspólne). Czułość sugestii VIP nie zmienia już progu presetów.
- **Migracja.** `SETTINGS_VERSION = 4`. Schemat 3 jest przenoszony przy starcie z kopią `settings-0.5.1.json` (dane 0.2.0 nadal trafiają do `settings-0.2.0.json`). Dawne wspólne `appRules`/`serviceRules` są kopiowane do każdego presetu wbudowanego z progiem z dawnej czułości. Próg 0 w kopiach dostaje tę wartość. Wyjątki kopii są łączone z globalnymi (unia, bez nowych akcji). Pola są czytane tylko przy migracji. Gdy pozostaną po migracji, walidacja je odrzuca.
- **Testy.** Testy jednostkowe w `src/watcher.rs` obejmują niezależność edycji, głęboką kopię, przełączanie, niezmienność wartości domyślnych, migrację 0.5.1 i niezależność ustawień globalnych. `tests/watcher-mock/tests/v03.rs::schema_3_from_0_5_1_migrates_once_and_keeps_pending_restore` uruchamia watchera na kopii (`DVO_QA_SETTINGS`), sprawdza kopię bajt w bajt, wartości globalne, kopie reguł, przywrócenie z dziennika i brak drugiej migracji.
- **Budowanie.** Pomocnik usług się nie zmienił. AppImage zbudowano z `DVO_SERVICE_HELPER` wskazującym binarkę z 0.5.0/0.5.1 (ten sam sha256).

## 0.5.3 · sugestie działań w tle i profile sugestii

- **Profile.** `watcher::SuggestionProfile` ma 5 wariantów, po jednym na preset wbudowany. `keeps(role)` określa role zachowywane (patrz README). `candidates::list` daje werdykt `kept` z powodem `profileKeeps` po ochronie, regule i wykluczeniu, a przed progiem. Przy werdykcie `suggest` pole `proposed` przyjmuje wartość `close`, `stopRestore` (gdy jednostka przechodzi `valid_unit`, nie jest krytyczna, a dla zakresu systemowego spełnia `unit_policy::eligible`) albo `notify`.
- **Przechowywanie.** `PresetRules::suggestion_profile: Option<_>`. Presety wbudowane poza Manual są zablokowane (`profile_locked`). Zapisany profil zablokowanego presetu nie przechodzi walidacji. Manual bez wpisu ma profil Manual. Kopia zapisuje profil źródła w `clone_preset`.
- **UI.** Karta **Działania w tle → Sugestie** (`rules::background`) oraz lista „Profil sugestii” w karcie i w **Opcjach presetu**, wyłączona dla zablokowanych presetów. **Zatwierdź…** otwiera edytor z proponowaną akcją.
- **Migracja.** `SETTINGS_VERSION = 5`. Schemat 4 ma kopię `settings-0.5.2.json`, a kopie dostają profil swojej bazy. Schemat 3 przechodzi obie migracje w jednym kroku i ma kopię `settings-0.5.1.json`.
- **Testy.** `built_in_presets_are_locked_to_their_own_profile`, `manual_and_copies_choose_profiles_with_correct_defaults`, `migration_from_0_5_2_assigns_default_profiles_and_keeps_rules`, `candidates::suggestion_profiles_keep_their_tools_and_propose_the_rest`, `candidates::restartable_services_are_suggested_with_stop_and_restore`, mock `v03::schema_4_from_0_5_2_gets_default_profiles` (`DVO_QA_SETTINGS_V4`). W `migration_from_0_2_0_and_restore_after_restart` dodano czekanie na usunięcie dziennika, bo test był wrażliwy na kolejność zdarzeń pod obciążeniem.

## 0.5.4 (17.12.2026)

- „Opcje presetu” przeniesione z paska wyboru presetu do głównego bloku sekcji Reguł, za „Ochronę” (`src/ui/rules.rs`, `navigation`). Testy `cargo test --locked`: 44 + 9 OK. Testów watchera nie powtarzano (zmiana tylko w UI). Wygląd nie sprawdzony w działającym oknie.

## 0.5.5 (17.12.2026)

- Sugestie w Działaniach w tle ujednolicone z sugestiami Programów priorytetowych: wspólny nagłówek `suggestion_panel` (krótki opis, wyszukiwarka, „Ustawienia sugestii”), wspólny wiersz `suggestion_row` (nazwa, jedna linia szczegółów, główny przycisk + opcjonalny). Tło: „rodzaj · VRAM · proponowana akcja”, „Dodaj regułę…” i „Wyklucz”; „Ustawienia sugestii” otwiera Opcje presetu (profil i próg). Powody, historia i werdykty zostają tylko w Podglądzie. `proposed_rule`, `exclude_button`, `candidate_kind` współdzielone z Podglądem. Testy `cargo test --locked`: 44 + 9 OK; testów watchera nie powtarzano (zmiana tylko w UI). Wygląd nie sprawdzony w działającym oknie.

## 0.5.6 (17.12.2026)

- Sugestie obu sekcji Reguł mają tę samą strukturę i logikę: zakładki „… · Sugestie · Podgląd” w Programach priorytetowych i w Działaniach w tle; wspólne `suggestion_panel`, `suggestion_row`, `suggestions_blocked` (niezapisane zmiany → monitorowanie wyłączone → sugestie wyłączone), `open_preset_options`.
- Nowy Podgląd programów priorytetowych (`priority_preview`): wykryte programy z `active_vips` (źródło, VRAM, faza, powód, VIP/Pominięto).
- „Ustawienia sugestii” w obu listach otwiera Opcje presetu. Nowy panel „Sugestie” w Opcjach presetu: pokazywanie sugestii, próg programów priorytetowych (MiB), próg w tle (MiB), profil sugestii. Panel „Sugestie VIP” usunięty z Ustawień.
- Model: `PresetRules.suggestions` i `PresetRules.priority_threshold_mib` (per preset). `SETTINGS_VERSION = 6`; migracja kopiuje dawne globalne `suggestionsEnabled`/`suggestionLevel` do każdego presetu (wbudowane tylko gdy różne od domyślnych), kopia `settings-0.5.5.json`. Pola globalne zostają w pliku tylko do migracji.
- Poprawka: opis trybu presetu nie znika już po wejściu w Opcje presetu (usunięty wczesny `return` w `presets`).
- Testy: `cargo test --locked` 45 + 9; `tests/watcher-mock/isolated.sh` 38 + 1 + 1 + 7 (1 ręczny pominięty); `watcher-check` 3/3. Wygląd nie sprawdzony w działającym oknie; migracja 5→6 sprawdzona testem jednostkowym, nie na kopii prawdziwego pliku.
