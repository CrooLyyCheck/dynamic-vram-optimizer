# Przekazanie pracy: Dynamic VRAM Optimizer 0.3.0

Zadanie źródłowe: `co/outputs/dynamic-vram-optimizer-prompt.md`. Kopia 0.2.0 przed zmianami: `co/outputs/Dynamic-VRAM-Optimizer-0.2.0-source.zip`.

## Stan (16.12.2026, 19:20)

**0.3.0 zbudowane i podmienione w `~/Applications/dynamic_vram_optimizer.appimage`** (kopia 0.2.0: `dvo-build/release-0.2.0.appimage`, źródła: `outputs/Dynamic-VRAM-Optimizer-0.3.0-source.zip`). Zrobione po pierwszym handoffie: `main.rs` + `launcher.rs` (gniazdo, `--prepare-launch`, `--version`, komendy), `tauri.conf.json`/capabilities (bez dekoracji), dialog przez `xdg-portal`, cały frontend, zgoda `launcherIntegration` (domyślnie wyłączona), poprawka wykrywania gier Wine (≥256 MiB VRAM, pomocnicze procesy wykluczone), ciche zdarzenia dla klas `game`/`productive`.

Testy: `watcher-mock/isolated.sh` (prywatna przestrzeń PID i /dev bez NVIDIA — bez tego testy łapią gry i programy Wine użytkownika), `watcher-check`: `cargo test --lib`, `smoke` na hoście, `lutris_live_wrappers` i `steam_detection` w `bwrap --unshare-pid`. Aplikacja: `cargo test --bin dynamic-vram-optimizer` w środowisku Ubuntu.

### Zrobione w `src-tauri/src/watcher*`
- `watcher.rs` zawiera schemat ustawień v3 (`version: 3`). Presety: `autoGaming`, `autoProductive`, `autoUniversal`, `autoStreaming`, `manual` oraz `custom:<id>` z listy `customPresets` (klony z własnymi `appRules`, `serviceRules`, `exceptions` i `thresholdMib`). Nowe pola to `applyPresetToProcesses`, `serviceRules`, `exceptions`, `excluded` i `prepareTimeoutSeconds`.
  - Migracja 0.2.0 (`Settings::migrate`): monitor→manual, local→autoGaming, stream→autoStreaming (bez reguły Sunshine), custom→`custom:legacy-0-2`. `rules{plasmazones,sunshine}` stają się `serviceRules`. Przełączniki `applyPreset*` pozostają bez zmian, więc nic nie włącza się po cichu. Przy starcie aplikacji powstaje kopia `settings-0.2.0.json`.
  - `Effective` = reguły aktywnego presetu (globalne albo z klonu).
  - Nowe żądania i komendy watchera: `prepare_launch(LaunchTarget)`, `cancel_prepare()` oraz `prepare_external(label) -> "ready"|"cancelled"|...`. Ta ostatnia funkcja blokuje i jest przeznaczona dla gniazda integracji launcherów.
  - Snapshot zawiera nowe pola: `activeVips` (wszystkie wykryte sesje z `triggers`, `reason`, `phase` i `gpuMib`), `recentSessions`, `episodes` (pomiary `beforeRules`/`targetsDone`/`ready`/`launched`/`vipStarted`/`vipSettled`/`restored` i `outcomes`), `candidates`, `protected`, `prepare` oraz `launchTargets` (katalog Lutris i biblioteka Steam). Pole `services` zawiera teraz dynamiczną listę jednostek pod zarządem (pola `id` w postaci „user:x.service”, `unit`, `scope`, `name`, `rule` i `owned`).
- `services.rs`: jednostki systemd są rozpoznawane z `/proc/<pid>/cgroup` (`parse_cgroup`; `app-*` i `*.scope` to aplikacje, nie usługi). Przywracanie działa dla dowolnej jednostki, a stare pliki `restore-plasmazones.json` i `restore-sunshine.json` są nadal obsługiwane. Odmowa uprawnień jest rozpoznawana jako osobny wynik.
- `protection.rs`: ochrona wbudowana (grupy desktop, session, audio, network, launchers, optimizer). `critical_unit` blokuje regułę stopRestore już przy walidacji. Ochrona obejmuje też procesy innych użytkowników, drzewo VIP, komponenty streamingu w Auto Streaming i wyjątki użytkownika.
- `detection.rs`: każda sesja ma powód decyzji: `profile`, `presetSource`, `prepared`, `manualPreset`, `sourceDisabled` lub `presetClass`. Sesja Lutris ma fazę `launcher`, `rendering` albo `remote`. Rozpoznawane są gry Wine spoza Steam i Lutris oraz programy produkcyjne (lista nazw albo trwałe użycie ≥2 GiB przez ≥30 s).
- `sessions.rs`: zdarzenia PL/EN „Wykryto · X · Lutris · pominięto · …”, ostrzeżenie o launcherze Lutris, który zakończył się bez procesu GPU, oraz epizody z pomiarami.
- `candidates.rs`: podgląd decyzji z werdyktami `rule`, `suggest`, `below`, `excluded` i `protected` oraz powodami. Historia odzyskanej pamięci trafia do `history.json`. Nieznana aplikacja nigdy nie jest zamykana bez wyraźnej reguły.
- `prepare.rs`: przygotowanie startu. Gotowość jest ogłaszana, gdy cele się zakończą i wolny VRAM jest stabilny przez 0,5 s (z limitem czasu). Następnie uruchamiane jest `lutris lutris:rungameid/ID`, `flatpak run net.lutris.Lutris …`, `steam steam://rungameid/ID` albo program. Uruchomiona sesja jest przejmowana jako VIP. Środowisko AppImage jest czyszczone przed startem. Biblioteka Steam jest czytana z `appmanifest_*.acf`.
- `applications.rs`: wyniki zamknięcia (requested, exited, noExit po 10 s, skipped, protected, denied). Mechanizm pidfd pozostał bez zmian.

### Testy (wszystkie zielone)
- `dvo-build/watcher-check`: `cargo test --lib`, 22 testy jednostkowe.
- `dvo-build/watcher-mock`: `bash fixture.sh` (mock systemctl, uruchamiać z `--test-threads=1`). Testy `lifecycle`, `overlap` oraz nowy `tests/v03.rs`:
  - FH6 z Lutris bez automatyzacji: sesja wykryta, decyzja `sourceDisabled`, cel testowy nie jest ruszany. Po zmianie opcji sesja staje się VIP i prawdziwy SIGTERM zamyka nieszkodliwą kopię `sleep`. Po sesji usługa jest przywracana.
  - Kilka VIP jednocześnie i przywrócenie po ostatnim; ochrona Sunshine w Auto Streaming.
  - Anulowanie przygotowania, gdy cel ignoruje SIGTERM, oraz pełny przebieg przygotowania bez danych GPU.
  - Migracja 0.2.0 i przywrócenie z wpisu dziennika po restarcie aplikacji.
- `watcher-check/tests/smoke.rs` i `lutris_live_wrappers.rs` wymagają hosta (NVML, lutris-wrapper, pga.db). Trzeba je dostosować: domyślny preset to teraz `"manual"`, a `services` ma 0 elementów, dopóki nie ma reguł.
- Uwaga: watcher chroni własne procesy potomne. W testach cele uruchamia się więc jako odłączone (`detached()` w v03.rs).

## 0.3.2 (16.12.2026)

Pomiar (build testowy z sondą rAF, okno na DP-3 3840×2160@240 Hz i HDMI-A-1 @144 Hz): WebKitGTK 2.52 (AppImage) i 2.54 (system) taktują ~60–70 kl./s we wszystkich wariantach (DMA-BUF, bez DMA-BUF, FORCE_SHM, bez kompozycji). W dzienniku: „Could not create a vblank monitor for display N: no drm node with CRTC found” → „falling back to timer” w procesie UI, choć GTK3 zwraca DP-3/HDMI-A-1 i 240/144 Hz, a DRM ma CRTC 470/201. To ograniczenie WebKitGTK, nie aplikacji. Dodano `src/smooth-wheel.ts`: kroki kółka (wheelDeltaY wielokrotność 60) animowane wykładniczo (τ 55 ms), z przełącznikiem w Ustawieniach (localStorage `dvo-smooth-wheel`). Gładzik, klawiatura i suwak bez zmian. Nie zweryfikowane na prawdziwym kółku przez agenta.

## 0.3.1 (16.12.2026, 19:32)

Poprawki po zgłoszeniu użytkownika (białe pasy i skaczące elementy przy przewijaniu kółkiem, migający pasek pod tabelą procesów GPU, suwak przestaje działać po wyjechaniu kursorem za okno):
- `main.rs` `webkit_defaults()`: przy sterowniku NVIDIA ustawia `WEBKIT_DISABLE_DMABUF_RENDERER=1`, jeśli użytkownik nie ustawił tej zmiennej sam. `prepare.rs` usuwa ją (lista w `DVO_SET_ENV`) przy uruchamianiu gier.
- `window_edges.rs`: odłącza handler `motion-notify-event` z tauri-runtime-wry (jego hit test uznaje każdy punkt poza oknem za krawędź i połyka ruch podczas przeciągania) i podpina własny: kursor zmiany rozmiaru tylko wewnątrz ramki 5×skala px i nigdy przy wciśniętym przycisku. Handler przycisku Tauri (start zmiany rozmiaru) zostaje.
- CSS: dokument się nie przewija; przewija się `.workspace-scroll` pod nagłówkiem (bez `position: sticky` w układzie), margines 10 px trzyma suwak poza strefą zmiany rozmiaru, `scrollbar-gutter: stable`. Tabela procesów ma jeden kontener przewijania (kontener shadcn `overflow: visible`), `table-layout: fixed`, bez poziomego paska.
- Tło WebView ustawiane na `--background` motywu (niedomalowane obszary nie są białe).
Nie zweryfikowane wizualnie przez agenta: wymaga restartu aplikacji i sprawdzenia przez użytkownika. Jeśli białe pasy zostaną, następny krok to `WEBKIT_DISABLE_COMPOSITING_MODE=1`.

## Do zrobienia
1. **`main.rs`**:
   - Komendy `prepare_launch`, `cancel_prepare`, okno: `minimize_window` itd. albo uprawnienia JS.
   - Gniazdo `$XDG_RUNTIME_DIR/dynamic-vram-optimizer.sock` (0600, kontrola UID przez `SO_PEERCRED`), które wywołuje `watcher.prepare_external(label)`.
   - Tryb CLI `--prepare-launch [--label X]` obsłużony przed builderem Tauri: łączy się z gniazdem, czeka na odpowiedź i kończy kodem 0. Bez działającej instancji też kończy się od razu, żeby nie blokować gry.
   - Polecenie do skopiowania w GUI. Lutris: „Pre-launch script” = `"<AppImage>" --prepare-launch`, z opcją „Wait for pre-launch script completion”. Steam: `sh -c '"<AppImage>" --prepare-launch; exec "$@"' sh %command%`.
2. **`tauri.conf.json`**: `"decorations": false`. W `capabilities/default.json` dodać `core:window:allow-start-dragging`, `allow-minimize`, `allow-toggle-maximize`, `allow-is-maximized`, `allow-start-resize-dragging` i `allow-unmaximize`. tao 0.38 sam obsługuje krawędzie zmiany rozmiaru okna bez dekoracji (`event_loop.rs:496`). AppImage nie wymusza `GDK_BACKEND`, więc aplikacja działa natywnie pod Waylandem.
3. **`Cargo.toml`**: `tauri-plugin-dialog = { version = "2", default-features = false, features = ["xdg-portal"] }` (rfd 0.18 korzysta wtedy z portalu przez zbus i pollster). Wersję podnieść do 0.3.0 także w `package.json` i `tauri.conf.json`.
4. **Frontend**:
   - `model.ts`: nowe typy.
   - `app.tsx`: `.shell-top` z `data-tauri-drag-region` na pustej części, przyciski minimalizacji, maksymalizacji lub przywracania oraz zamknięcia do zasobnika (`close_panel`). Osobna akcja „Zakończ” pozostaje.
   - `rules-page.tsx`: 6 presetów i klonowanie, przełącznik „Programy spoza launcherów”, reguły usług na liście `serviceRules`, podgląd kandydatów z przyciskami zatwierdź (powiadom, zamknij, zatrzymaj i przywróć) lub wyklucz, lista chronionych z wyjątkami, limit przygotowania.
   - `resources.tsx`: panel „Przygotuj VRAM i uruchom” (Lutris, Steam, program, postęp, anulowanie) oraz karty sesji z powodem i epizodów z pomiarami.
   - `services-page.tsx`: dynamiczne `services`.
   - Wszystkie teksty w PL i EN.
5. **Build**: `bash work/dvo-build/ubuntu-build.sh npm run tauri build -- --bundles appimage`. Atomowo podmienić `~/Applications/dynamic_vram_optimizer.appimage` (cp do pliku tymczasowego, chmod +x, mv).
6. **Weryfikacja na hoście**: KDE Wayland (pasek, skalowanie), okno portalu KDE (wybór pliku, anulowanie, spacje w ścieżce), NVML, rzeczywisty wpis Lutris FH6 (ID 19) z przyczyną decyzji widoczną w GUI. Nie przedstawiać testu zastępczego jako pomiaru gry.
