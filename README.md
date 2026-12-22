# Dynamic VRAM Optimizer 0.5.6

Monitor VRAM i watcher reguł dla Linuksa. Interfejs działa w GTK4 i Ruście, w tym samym procesie co watcher. Watcher wykrywa gry i procesy produkcyjne, pozwala przygotować wolny VRAM przed uruchomieniem i przywraca usługi, które sam zatrzymał.

## Uruchomienie

AppImage jest przeznaczony dla Linuksa x86-64 z glibc ≥2.39. Korzysta z systemowej sesji graficznej i sterownika GPU. Do montowania pliku służy FUSE. W środowisku bez możliwości montowania uruchom plik z `APPIMAGE_EXTRACT_AND_RUN=1`. Odczyt pamięci wymaga NVML dostarczanej przez sterownik NVIDIA. Przy braku NVML działają wykrywanie, zdarzenia i reguły.

AppImage zawiera GTK 4.14 z Ubuntu 24.04, powiązane biblioteki, loadery GdkPixbuf, schematy GSettings i ikony. Gdy obecne jest systemowe GTK ≥4.24, uruchamia aplikację z tym stosem. GTK 4.14 osiągało niższą częstotliwość na monitorze 240 Hz przy skali 1,5 na testowanym zestawie NVIDIA RTX 5080/KDE Wayland. GTK samo wybiera renderer. `DVO_BUNDLED_GTK=1` uruchamia wariant dołączony, np. przy porównywaniu renderowania między wydaniami GTK.

`--version` wypisuje wersję. `--background` uruchamia watchera w zasobniku. Kolejne zwykłe uruchomienie podnosi panel. Zamknięcie panelu zwalnia okno i jego widgety. **Zakończ** w panelu lub zasobniku przywraca usługi przed zakończeniem watchera.

## Reguły i uruchamianie gier

1. W **Regułach** wybierz **Auto Gaming**, **Auto Productive**, **Auto Universal**, **Auto Streaming**, **Manual** lub własny klon presetu.
2. W **Programach priorytetowych** ustaw, które gry i aplikacje uruchamiają optymalizację. Możesz skonfigurować wykrywanie Steam, Lutris i programów spoza launcherów oraz dodać własne dopasowania.
3. W **Działaniach w tle** ustaw, co dzieje się podczas sesji programu priorytetowego. Dodaj regułę dla procesu lub usługi, zatwierdź propozycję z karty **Sugestie** albo wykorzystaj podgląd decyzji. Reguła może tylko powiadomić, zamknąć aplikację albo zatrzymać i po sesji przywrócić usługę.
4. Kliknij **Zapisz zmiany** w pasku tytułowym. Niezapisane zmiany kilku presetów są zachowane przy przełączaniu między nimi. W **Zasobach** zobaczysz użycie pamięci, sesje i powody decyzji, pomiary przed i po akcjach oraz tabelę procesów GPU.

**Zasoby → Przygotuj VRAM i uruchom** stosuje zaakceptowane reguły aktywnego presetu. Czeka na zakończenie celów oraz stabilny VRAM w ramach ustawionego limitu, a potem uruchamia wpis Lutris, grę Steam lub program. Panel pozwala anulować przygotowanie i pokazuje jego przebieg. Możesz użyć systemowego okna wyboru pliku albo wpisać ścieżkę programu.

**Ustawienia → Uruchamianie gier ze Steam i Lutris** zawiera zgodę i gotowe polecenia. W Lutris wpisz komendę z panelu jako skrypt przed uruchomieniem i włącz czekanie na jego zakończenie. W Steam skopiuj komendę do opcji uruchamiania wybranej gry. Opcja `--label "Nazwa gry"` ustawia etykietę. Klient komunikuje się przez gniazdo `$XDG_RUNTIME_DIR/dynamic-vram-optimizer.sock` z trybem 0600 i sprawdzeniem UID. Zawsze kończy się kodem 0, więc brak działającego Optimizer nie blokuje startu gry.

Gry wykryte po uruchomieniu mogą uruchamiać reguły już po ustaleniu przez silnik puli pamięci. Zdalny renderer ma własny VRAM, a samo zamrożenie procesu nie zwalnia VRAM.

## Presety i ustawienia wspólne

Od 0.5.2 każdy preset jest niezależny. Do presetu należą: reguły procesów (**Działania w tle → Procesy**), reguły usług (**Usługi**) i ustawienia sugestii (**Opcje presetu → Sugestie**): włączenie sugestii, próg programów priorytetowych, próg działań w tle i profil sugestii. Preset własny ma też nazwę, preset bazowy i trzy przełączniki priorytetu. Zmiana w jednym presecie nie zmienia żadnego innego. Strona Reguł podpisuje każdą sekcję jako należącą do wybranego presetu albo wspólną.

- **Presety wbudowane** (Auto Gaming, Auto Productive, Auto Universal, Auto Streaming, Manual) mają niezmienne wartości domyślne zapisane w programie: przełączniki priorytetu, brak reguł i próg 512 MiB. Zmiany użytkownika są przechowywane osobno dla każdego presetu wbudowanego. **Opcje presetu → Przywróć domyślne** usuwa tylko zmiany wybranego presetu.
- **Utwórz kopię** tworzy preset własny jako pełną kopię wybranego presetu, wbudowanego lub własnego: reguły, próg, preset bazowy i przełączniki. Kopia nie ma powiązania ze źródłem.
- **Wspólne dla wszystkich presetów**: lista programów priorytetowych, wykrywanie Steam/Lutris i przełączniki „Nadaj priorytet…”, wykluczenia z sugestii, wyjątki ochrony (**Reguły → Ochrona**) oraz stała zgoda na usługi systemowe. W **Ustawieniach** są: język, motyw, autostart, monitorowanie i częstotliwość pomiarów, limit przygotowania startu, ostrzeżenie o niskim VRAM i zgoda na integrację z launcherami.

### Sugestie działań w tle i profile sugestii

**Działania w tle → Sugestie** proponuje procesy GPU i usługi powyżej progu presetu, które warto zamknąć lub zatrzymać. Aplikacja dostaje proponowaną akcję **Zamknij**. Usługa, którą Optimizer może zatrzymać i przywrócić po sesji, dostaje akcję **Zatrzymaj i przywróć**. Usługa systemowa wymaga do tego uprawnień. Pozostałe usługi dostają tylko **Powiadom**. **Zatwierdź…** otwiera edytor reguły z wypełnioną akcją. Sugestia nigdy nie działa sama. Ochrona, wyjątki, wykluczenia i próg presetu mają pierwszeństwo przed sugestią.

O tym, które rodzaje programów są tylko pokazywane i zachowywane, decyduje **profil sugestii** presetu. Rodzaje programów to: streaming, program do pracy z GPU, edytor lub dokumenty, przeglądarka, komunikacja lub muzyka oraz inne.

| Profil | Zachowuje | Proponuje |
|---|---|---|
| Auto Gaming | nic poza ochroną wbudowaną | wszystko powyżej progu |
| Auto Productive | programy do pracy z GPU, edytory | przeglądarki, komunikację, streaming, inne |
| Auto Universal | programy do pracy z GPU, edytory, przeglądarki | komunikację, streaming, inne |
| Auto Streaming | streaming i zdalny pulpit (OBS, Sunshine…), komunikację | przeglądarki, edytory, programy do pracy z GPU, inne |
| Manual | programy do pracy z GPU, edytory, komunikację, streaming | przeglądarki i nierozpoznane programy GPU |

Presety wbudowane mają zablokowany profil 1:1, np. Auto Gaming zawsze używa profilu Auto Gaming. Profil zmienisz w **Manual** (domyślnie Manual) i w kopiach (domyślnie profil presetu źródłowego). Służy do tego lista w **Sugestiach** i w **Opcjach presetu**. Wybór należy do danego presetu.

## Ochrona i dane

Usługi są rozpoznawane po jednostkach systemd przypisanych do procesów. Watcher przywraca tę samą instancję usługi, której zatrzymanie zapisał, także po restarcie. Reguła nie zatrzyma usług sesji, sieci, dźwięku, portalu ani D-Bus. Watcher chroni pulpit, aplikację, launchery, drzewa VIP i procesy innych użytkowników. W Auto Streaming chroni również wykryte komponenty streamingu. Własne wyjątki ustawisz w **Reguły → Ochrona**. Obowiązują we wszystkich presetach i mają pierwszeństwo przed regułami presetu.

Konfiguracja nadal znajduje się w `${XDG_CONFIG_HOME:-~/.config}/io.dynamic-vram.optimizer/`. Przy pierwszym uruchomieniu 0.5.2 plik `settings.json` w formacie 0.3.2–0.5.1 (schemat 3) jest przenoszony do schematu 4. Kopia poprzedniego pliku zostaje w `settings-0.5.1.json`. Wspólne reguły presetów wbudowanych trafiają jako osobna kopia do każdego z nich, z progiem wynikającym z dotychczasowej czułości sugestii. Własne presety z progiem 0 dostają tę samą wartość. Wyjątki dotychczasowych kopii są dołączane do wspólnej listy wyjątków. Profile, historia, język i dzienniki przywracania pozostają bez zmian. Wersja 0.5.1 nie odczyta pliku schematu 4. Aby do niej wrócić, przywróć `settings-0.5.1.json`. Wersja 0.5.3 przenosi pliki 0.5.1 i 0.5.2 (schemat 4) do schematu 5. Kopia pliku 0.5.2 trafia do `settings-0.5.2.json`. Kopie dostają profil sugestii swojego presetu bazowego, a reguły pozostają bez zmian. Wersja 0.5.6 przenosi plik schematu 5 do schematu 6. Dotychczasowe globalne ustawienia sugestii VIP (włączenie i czułość) trafiają do każdego presetu, a kopia pliku 0.5.5 trafia do `settings-0.5.5.json`. Import języka i motywu korzysta z istniejącego pliku `ui-language` oraz odczytu poprzednich preferencji WebKit z `XDG_DATA_HOME`. GTK zapisuje następne zmiany w `ui-language` i `ui-theme`. Nadal obsługiwane są starsze dane 0.2.0. Autostart zachowuje identyfikator wpisu `autostart/io.dynamic-vram.optimizer.desktop`.

### Uprawnienia do usług systemowych

Ustaw dla jednostki systemowej akcję **Zatrzymaj i przywróć**. W **Reguły → Działania w tle → Usługi → Zarządzaj…** wybierz **Zainstaluj pomocnika…**. Instalacja wymaga zgody administratora w systemowym oknie polkit. Potrzebne są Linux z systemd, polkit z agentem graficznym oraz Python 3 do instalacji.

- **Zgoda na sesję** dotyczy jednostek wymienionych przy zatwierdzeniu. Przy ręcznym starcie system zapyta od razu. Po automatycznym wykryciu gry wybierz **Zezwól na tę sesję** w panelu. Ta sama zgoda pokrywa przywrócenie usług po sesji.
- **Stała zgoda** ma zakres konta i konkretnej jednostki. Akcja zbiorcza zatwierdza tylko jednostki wymienione w chwili udzielania zgody. Cofnięcie blokuje następne zatrzymania, a usługi już zatrzymane mogą wrócić.
- Optimizer nadal działa na zwykłym koncie. Komponent systemowy sprawdza konto i zakres zgody oraz potwierdza stan usługi przed przywróceniem.

## Budowanie i testy

Do zwykłej kompilacji potrzebne są Rust, biblioteki deweloperskie GTK ≥4.14 i kompilator C. Użyj `cargo build --release --locked`. Do odtworzenia AppImage ustaw `DVO_BUILD_ROOT` na przygotowane środowisko `dvo-build` z izolowanym Ubuntu 24.04 oraz `APPIMAGETOOL` i `APPIMAGE_RUNTIME` na pliki narzędzia i runtime x86-64. Uruchom `packaging/build-appimage.sh /ścieżka/wydanie.AppImage`. Skrypt buduje z ograniczonym priorytetem.

- `bwrap --dev-bind / / --unshare-pid --proc /proc --dev /dev cargo test --locked` sprawdza backend, integrację CLI oraz logikę formatowania, preferencji i edytorów.
- `bash tests/watcher-mock/isolated.sh` uruchamia testy z mockiem systemctl bez dostępu do sesji gier użytkownika. Z `DVO_QA_SETTINGS=/ścieżka/kopia-0.5.1.json` i `DVO_QA_SETTINGS_V4=/ścieżka/kopia-0.5.2.json` testy migracji schematów 3 i 4 przenoszą kopie rzeczywistych plików w katalogu testowym.
- W `tests/watcher-check` uruchom `cargo test --locked --test smoke` bezpośrednio na hoście z NVIDIA. Testy `lutris_live_wrappers` i `steam_detection` uruchom w bwrap z osobną przestrzenią PID i minimalnym `/dev`. Test Lutris używa wrapperów i katalogu Lutris z komputera testowego, uruchamiając przez nie kopie testowe `sleep`.

Do pomiaru renderera służy `--renderer-probe DP-3` albo nazwa innego złącza. Pomiar raportuje monitor, skalę, rozmiar, renderer i zdarzenia `GdkFrameClock::after-paint`. Profilowanie prawdziwych widoków korzysta z `DVO_PROFILE_UI=1`, testowego identyfikatora aplikacji i akcji GApplication `profile` z nazwą monitora. Uruchamiaj próby w osobnych katalogach XDG.
