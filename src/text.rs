//! Labels and messages carried over from the bilingual 0.3.2 dashboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lang {
    #[default]
    Pl,
    En,
}

impl Lang {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "pl" => Some(Self::Pl),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Pl => "pl",
            Self::En => "en",
        }
    }

    pub(crate) fn t(self, text: &str) -> &str {
        match self {
            Self::Pl => text,
            Self::En => english(text),
        }
    }
}

fn english(text: &str) -> &str {
    match text {
        "Gdy działa program priorytetowy (VIP), Optimizer może zamknąć wybrane procesy i zatrzymać usługi w tle." => "While a priority app (VIP) runs, Optimizer can close selected processes and stop background services.",
        "Programy priorytetowe" => "Priority apps",
        "Działania w tle" => "Background actions",
        "Ochrona" => "Protection",
        "Ta sekcja jest wspólna dla wszystkich presetów. Ustawienia aplikacji znajdziesz w Ustawieniach." => "This section is shared by all presets. App settings are in Settings.",
        "Dotyczy tylko presetu „" => "Applies only to the “",
        "”. Inne presety mają własne reguły i próg." => "” preset. Other presets keep their own rules and threshold.",
        "Moja lista" => "My list",
        "Wykrywanie" => "Detection",
        "Sugestie" => "Suggestions",
        "Usługi" => "Services",
        "Podgląd" => "Preview",
        "Propozycje do listy priorytetowej" => "Suggested priority apps",
        "Ustawienia sugestii" => "Suggestion settings",
        "Co stanie się w tle?" => "What will happen in the background?",
        "Podgląd pokazuje zapisane reguły dla bieżących procesów GPU i usług. Wykluczenie z sugestii dotyczy wszystkich presetów." => "The preview uses saved rules for current GPU processes and services. Excluding a suggestion affects every preset.",
        "Zapisz zmiany, aby zobaczyć podgląd wybranego presetu." => "Save changes to preview the selected preset.",
        "Włącz monitorowanie w Ustawieniach, aby zobaczyć podgląd." => "Turn on monitoring in Settings to see the preview.",
        "Opcje presetu" => "Preset options",
        "Utwórz kopię" => "Make a copy",
        "Tryb ręczny. Rozpocznij sesję w Zasobach lub przygotuj start gry." => "Manual mode. Start a session in Resources or prepare a game launch.",
        "Priorytet dla programów z listy. Możesz też włączyć wykrywanie gier i programów do pracy z GPU." => "Prioritizes listed apps. You can also enable detection for games and GPU workloads.",
        "Priorytet dla programów z listy. Możesz też włączyć wykrywanie gier." => "Prioritizes listed apps. You can also enable game detection.",
        "Priorytet dla programów z listy. Możesz też włączyć wykrywanie programów do pracy z GPU." => "Prioritizes listed apps. You can also enable detection for GPU workloads.",
        "Automatycznie tylko dla programów z listy." => "Automatically prioritizes only listed apps.",
        " Streaming i zdalny pulpit są chronione." => " Streaming and remote desktop apps are protected.",
        "Preset bazowy" => "Base preset",
        "Usunięcie presetu usunie też jego reguły." => "Deleting this preset also removes its rules.",
        "Przywróć domyślne" => "Reset to defaults",
        "Ustawienia domyślne presetu" => "Preset defaults",
        "Wbudowany preset zaczyna bez reguł procesów i usług, z progiem 512 MiB. Przywrócenie usuwa tylko zmiany tego presetu." => "A built-in preset starts with no process or service rules and a 512 MiB threshold. Resetting removes only this preset's changes.",
        "Przywrócić domyślne ustawienia presetu „" => "Reset preset “",
        "Reguły procesów i usług tego presetu zostaną usunięte, a próg wróci do 512 MiB. Inne presety, ich kopie i ustawienia wspólne pozostaną bez zmian. Zmiana zacznie obowiązywać po zapisaniu." => "This preset's process and service rules will be removed and its threshold returns to 512 MiB. Other presets, their copies and shared settings stay unchanged. The change takes effect after saving.",
        "Automatyczne wykrywanie" => "Automatic detection",
        "Te ustawienia są wspólne. Gra lub program spoza listy uruchomi optymalizację, jeśli pozwalają na to preset i poniższe przełączniki." => "These settings are shared. Apps outside your list trigger optimization when both the preset and the switches below allow it.",
        "Monitorowanie" => "Monitoring",
        "Dotyczy wszystkich presetów, także własnych." => "Applies to all presets, including custom ones.",
        "Włącz monitorowanie" => "Enable monitoring",
        "Moje programy priorytetowe" => "My priority apps",
        "Lista jest wspólna dla wszystkich presetów. W trybie automatycznym każdy włączony wpis uruchamia optymalizację." => "All presets share this list. In automatic mode, each enabled app starts optimization.",
        "Usługi podczas optymalizacji" => "Services during optimization",
        "Procesy podczas optymalizacji" => "Processes during optimization",
        "Zmiana bazy resetuje poniższe trzy przełączniki. Manual wymaga ręcznego startu." => "Changing the base resets the three switches below. Manual requires a manual start.",
        "Priorytet dla gier" => "Prioritize games",
        "Priorytet dla programów do pracy z GPU" => "Prioritize GPU workloads",
        "Próg sugestii w tle (MiB)" => "Background suggestion threshold (MiB)",
        "Minimalne zużycie VRAM, od którego podgląd tego presetu proponuje działanie. Wpisz 0, aby pokazać wszystkie procesy GPU." => "Minimum VRAM usage at which this preset's Preview suggests an action. Enter 0 to show every GPU process.",
        "Kopia dostaje własne kopie reguł procesów, usług, progu i przełączników presetu źródłowego. Późniejsze zmiany jednego presetu nie zmieniają drugiego. Lista priorytetowa i ochrona są wspólne." => "The copy gets its own copies of the source preset's process rules, service rules, threshold and switches. Later changes to one preset never change the other. The priority list and protection are shared.",
        "Kopiuj z presetu" => "Copy from preset",
        "Zachowany przez profil" => "Kept by profile",
        "Zatwierdź…" => "Approve…",
        "Profil sugestii" => "Suggestion profile",
        "Wbudowany preset zawsze używa własnego profilu. Inny profil wybierzesz w presecie Manual lub w kopii." => "A built-in preset always uses its own profile. Choose another profile in the Manual preset or in a copy.",
        "Profil należy tylko do tego presetu." => "The profile belongs to this preset only.",
        "Auto Gaming proponuje zamknięcie lub zatrzymanie wszystkich programów i usług w tle powyżej progu, poza chronionymi." => "Auto Gaming proposes closing or stopping every background app and service above the threshold, except protected ones.",
        "Auto Productive zachowuje programy do pracy z GPU i edytory. Proponuje przeglądarki, komunikatory, streaming i inne programy." => "Auto Productive keeps GPU work apps and editors. It proposes browsers, chat apps, streaming and other programs.",
        "Auto Universal zachowuje programy do pracy z GPU, edytory i przeglądarki. Proponuje komunikatory, streaming i inne programy." => "Auto Universal keeps GPU work apps, editors and browsers. It proposes chat apps, streaming and other programs.",
        "Auto Streaming zachowuje narzędzia streamingu i zdalnego pulpitu (OBS, Sunshine i podobne) oraz komunikatory. Proponuje przeglądarki, edytory, programy do pracy z GPU i inne." => "Auto Streaming keeps streaming and remote desktop tools (OBS, Sunshine and similar) and chat apps. It proposes browsers, editors, GPU work apps and others.",
        "Manual proponuje tylko przeglądarki i nierozpoznane programy GPU. Zachowuje programy do pracy z GPU, edytory, komunikatory i streaming." => "Manual proposes only browsers and unrecognised GPU programs. It keeps GPU work apps, editors, chat apps and streaming.",
        "Sugestie są wyłączone w Opcjach presetu." => "Suggestions are off in Preset options.",
        "Zapisz zmiany, aby zobaczyć sugestie wybranego presetu." => "Save changes to see the selected preset’s suggestions.",
        "Brak nowych sugestii przy tym progu." => "No new suggestions at this threshold.",
        "Próg" => "Threshold",
        "Na podstawie użycia VRAM wykrytych procesów i usług." => "Based on VRAM use of detected processes and services.",
        "Co dostanie priorytet?" => "What gets priority?",
        "Podgląd pokazuje wykryte programy priorytetowe i decyzję zapisanego presetu." => "Preview shows detected priority apps and the saved preset’s decision.",
        "Brak wykrytych programów priorytetowych w bieżącym pomiarze." => "No priority apps detected in the current measurement.",
        "Sugestie programów priorytetowych i działań w tle w tym presecie. Nic nie zmienia się bez Twojej reguły." => "Priority app and background action suggestions in this preset. Nothing changes without your rule.",
        "Próg sugestii programów priorytetowych (MiB)" => "Priority app suggestion threshold (MiB)",
        "Minimalne zużycie VRAM, od którego preset proponuje program do listy priorytetowej. Gry ze Steam i Lutris są proponowane zawsze." => "Minimum VRAM use for this preset to suggest an app for the priority list. Steam and Lutris games are always suggested.",
        "Propozycje działań w tle" => "Suggested background actions",
        "Szukaj procesu lub usługi" => "Find a process or service",
        "Brak sugestii dla tego profilu i progu. Wszystkie decyzje zobaczysz w Podglądzie." => "No suggestions for this profile and threshold. Preview shows every decision.",
        "profil sugestii zachowuje ten rodzaj programów" => "the suggestion profile keeps this kind of program",
        "usługi nie da się bezpiecznie zatrzymać i przywrócić" => "this service cannot be stopped and restored safely",
        "Dotyczy wszystkich presetów. Wyjątek nigdy nie zostanie zamknięty ani zatrzymany, także gdy preset ma dla niego regułę." => "Applies to all presets. An exception is never closed or stopped, even when a preset has a rule for it.",
        "Te ustawienia dotyczą całej aplikacji i wszystkich presetów. Reguły wybranego presetu ustawisz w Regułach." => "These settings apply to the whole app and every preset. Set the selected preset's rules in Rules.",
        "Dotyczy wszystkich presetów." => "Applies to all presets.",
        "Nadaj priorytet grom Steam" => "Prioritize Steam games",
        "Także grom spoza listy priorytetowej." => "Includes games outside your priority list.",
        "Nadaj priorytet grom Lutris" => "Prioritize Lutris games",
        "Także wpisom spoza listy priorytetowej." => "Includes entries outside your priority list.",
        "Nadaj priorytet programom spoza Steam i Lutris" => "Prioritize apps outside Steam and Lutris",
        "Częstotliwość pomiarów" => "Sampling interval",
        "Co ile sekund sprawdzać procesy i zużycie VRAM." => "How often to check processes and VRAM usage, in seconds.",
        "Ile sekund czekać na zwolnienie pamięci przed startem gry." => "How long to wait for memory to free up before launching a game, in seconds.",
        "Ostrzegaj, gdy wolna pamięć VRAM spadnie poniżej" => "Warn when free VRAM drops below",
        "Dodaj program" => "Add app",
        "Dodaj program z pliku albo wybierz go w Sugestiach." => "Add an app from a file or choose one in Suggestions.",
        "Dodaj regułę…" => "Add rule…",
        "Dodaj proces" => "Add process",
        "Bez reguły Optimizer nie zamknie żadnego procesu." => "Optimizer closes no processes without a rule.",
        "Wybierz, które procesy zamknąć, a o których tylko powiadomić. Zamknięte programy uruchom ponownie ręcznie." => "Choose which processes to close and which to be notified about. Reopen closed apps manually.",
        "Bez reguły Optimizer nie zatrzyma żadnej usługi." => "Optimizer stops no services without a rule.",
        "Po sesji Optimizer przywróci tylko usługi, które sam zatrzymał. Usługi sesji, D-Bus, dźwięku i sieci są chronione." => "After the session, Optimizer restores only services it stopped. Session, D-Bus, audio and network services are protected.",
        "Procesy innych użytkowników i aktywne programy priorytetowe" => "Other users’ processes and active priority apps",
        "Obejmuje też powiązane procesy podrzędne i nadrzędne." => "Includes related child and parent processes.",
        "Uruchamianie gier ze Steam i Lutris" => "Launching games from Steam and Lutris",
        "Przygotowanie pamięci przed startem gry we wszystkich presetach." => "Prepare memory before game launch across all presets.",
        "Zezwól na przygotowanie pamięci przed startem" => "Allow memory preparation before launch",
        "Program priorytetowy" => "Priority app",
        "Program lub wpis Lutris z listy wspólnej dla wszystkich presetów." => "An app or Lutris entry on the priority list shared by all presets.",
        "Proces w tle" => "Background process",
        "Usługa w tle" => "Background service",
        "Co zrobić podczas optymalizacji?" => "What should happen during optimization?",
        "W sekcji Usługi otwórz Uprawnienia usług, aby zezwolić na zatrzymanie raz na sesję lub na stałe." => "Open Service permissions under Services to allow stopping this service once per session or until revoked.",
        "Typ usługi" => "Service type",
        "Systemowa" => "System",
        "Wybierz usługę…" => "Choose a service…",
        "Wykryta usługa" => "Detected service",
        "Pełna nazwa usługi" => "Full service name",
        "Dodaj usługę w Regułach. Wybierz Działania w tle, a następnie Usługi." => "To add a service, open Rules and choose Background actions, then Services.",
        "Uprawnienia usług" => "Service permissions",
        "Zarządzaj…" => "Manage…",
        "Usługi systemowe wymagają zgody. Stała zgoda obowiązuje we wszystkich presetach." => "System services require permission. Persistent permission applies to all presets.",
        "Zezwól na tę sesję" => "Allow this session",
        "Domyślnie jedna zgoda obejmuje bieżącą sesję. Przy ręcznym starcie system zapyta od razu. Po wykryciu gry kliknij „Zezwól na tę sesję”. Przywracanie usług nie wymaga kolejnej zgody." => "By default, one approval covers the current session. A manual start prompts immediately. After game detection, click “Allow this session”. Restoring services needs no further approval.",
        "Stała zgoda działa od razu dla tego konta na tym komputerze, we wszystkich presetach. Inne programy tego konta też mogą wtedy wstrzymać wymienione usługi. Cofnięcie nie blokuje przywracania." => "Persistent access applies immediately to this account on this computer across all presets. Other programs under this account can also stop the listed services. Revoking access still permits restoration.",
        "Oczekiwanie na zgodę administratora na instalację…" => "Waiting for administrator approval to install…",
        "Potwierdź dokładną listę usług w oknie polkit…" => "Confirm the exact list of services in the polkit prompt…",
        "Sprawdzam uprawnienia…" => "Checking permissions…",
        "Nie zainstalowano pomocnika. Sprawdź agenta polkit, dostęp do zapisu i istniejące pliki. Instalator nie nadpisuje innej wersji." => "Helper installation failed. Check the polkit agent, write access and existing files. The installer will not overwrite a different version.",
        "Brak zgody. Możliwe anulowanie lub brak aktywnej sesji z agentem polkit." => "Permission denied. The prompt may have been cancelled or the active session may lack a polkit agent.",
        "Sprawdź nazwę i dostępność usługi. Podaj nazwę kanoniczną zamiast aliasu." => "Check the service name and availability. Use its canonical name instead of an alias.",
        "Pomocnik nie odpowiada. Sprawdź systemd i polkit, a następnie odśwież." => "Helper unavailable. Check systemd and polkit, then refresh.",
        "Odśwież zgody" => "Refresh permissions",
        "Pomocnik usług nie jest aktywny" => "Service helper inactive",
        "Jednorazowa instalacja dodaje mały program systemowy, gniazdo systemd i dwie akcje polkit. Wymaga zaufanego AppImage, systemd, Python 3, pkexec i graficznego agenta polkit. Bez pomocnika obowiązują dotychczasowe uprawnienia systemd." => "One-time setup installs a small system program, a systemd socket and two polkit actions. Requires a trusted AppImage, systemd, Python 3, pkexec and a graphical polkit agent. Existing systemd permissions apply without the helper.",
        "Zainstaluj pomocnika…" => "Install helper…",
        "Brakuje wymaganych narzędzi lub pakietu instalacyjnego AppImage." => "Required tools or the AppImage installer payload are missing.",
        "Pomocnik aktywny · automatyczne przywracanie" => "Helper active · automatic restoration",
        "Ten preset nie ma kwalifikujących się reguł zatrzymania usług systemowych." => "This preset has no eligible system service stop rules.",
        "Zgoda dla wszystkich obejmuje tylko poniższe reguły bieżącego presetu, także niezapisane. Nowe usługi wymagają osobnej zgody." => "Bulk approval covers only the current preset rules below, including unsaved edits. New services require separate approval.",
        "Stała zgoda" => "Allowed until revoked",
        "Cofnij" => "Revoke",
        "Raz na sesję" => "Once per session",
        "Zezwól na stałe…" => "Allow until revoked…",
        "Zezwól na stałe dla wszystkich z listy…" => "Allow all listed services until revoked…",
        "Stała zgoda poza bieżącą listą" => "Persistent access outside this list",
        "Cofnij wszystkie stałe zgody tego konta" => "Revoke all persistent permissions for this account",
        "Aktywna" => "Running",
        "Aktywne VIP" => "Active VIPs",
        "Aktywny preset" => "Active preset",
        "Anulowano" => "Cancelled",
        "Anulowano. Usługi i aplikacje wracają według reguł." => "Cancelled. Services and apps return according to the rules.",
        "Anuluj" => "Cancel",
        "Aplikacja" => "Application",
        "Aplikacja nie działa z pliku AppImage. Polecenie wskazuje bieżący plik programu." => "The app is not running from an AppImage. The command points at the current program file.",
        "Aplikacja przywróci usługi, które zatrzymała." => "The app will restore any services it stopped.",
        "Architektura" => "Architecture",
        "Autostart wyłączony." => "Startup disabled.",
        "Autostart włączony." => "Startup enabled.",
        "Bez tej zgody polecenie kończy się od razu i gra startuje bez przygotowania." => "Without this consent the command exits immediately and the game starts without preparation.",
        "Brak pasujących sugestii." => "No matching suggestions.",
        "Brak pomiaru NVIDIA NVML" => "No NVIDIA NVML reading",
        "Brak procesów GPU do oceny w bieżącym pomiarze." => "No GPU processes to judge in the current sample.",
        "Brak procesów GPU w bieżącym pomiarze." => "No GPU processes in the current sample.",
        "Brak procesów pasujących do filtra." => "No processes match the filter.",
        "Brak wykrytych sesji." => "No detected sessions.",
        "Brak własnych wyjątków." => "No exceptions yet.",
        "Brak zdarzeń dla wybranego filtra." => "No events match the current filter.",
        "Błąd" => "Error",
        "Błąd usługi" => "Service failed",
        "Cele reguł" => "Rule targets",
        "Cele zakończone" => "Targets done",
        "Chronione procesy" => "Protected processes",
        "Chroniony" => "Protected",
        "Chroń streaming i zdalny pulpit" => "Protect streaming and remote desktop",
        "Ciemny" => "Dark",
        "Co wykrył watcher i dlaczego reguły działają albo nie." => "What the watcher detected and why rules do or do not act.",
        "Czas" => "Elapsed",
        "Czekam na stabilny wolny VRAM…" => "Waiting for stable free VRAM…",
        "Czuwanie" => "Standby",
        "Diagnostyka" => "Diagnostics",
        "Do pomiaru potrzebna jest obsługiwana karta i sterownik NVIDIA." => "Monitoring requires a supported NVIDIA GPU and driver.",
        "Do zasobnika" => "Close to tray",
        "Dodaj" => "Add",
        "Dodaj usługę" => "Add service",
        "Dopasuj według" => "Match by",
        "Dołącz te informacje do zgłoszenia błędu." => "Include these details in a bug report.",
        "Dziennik zdarzeń" => "Event log",
        "Dźwięk" => "Audio",
        "Edytuj" => "Edit",
        "Gniazdo integracji nie jest aktywne w tej instancji." => "The integration socket is not active in this instance.",
        "Gotowe do startu" => "Ready to launch",
        "Gotowe po zakończeniu celów. Brak danych GPU, więc nie zmierzono pamięci." => "Ready once targets exited. No GPU data, so memory was not measured.",
        "Gotowe: cele zakończone, wolny VRAM stabilny przez 0,5 s." => "Ready: targets exited and free VRAM held steady for 0.5 s.",
        "Gra Steam" => "Steam game",
        "Grafika" => "Graphics",
        "Grafika i obliczenia" => "Graphics and compute",
        "Gry Wine zajmujące co najmniej 256 MiB VRAM i programy produkcyjne, jeśli obejmuje je preset." => "Wine games holding at least 256 MiB of VRAM and production apps, when the preset includes them.",
        "Gry uruchomione poza aplikacją są wykrywane automatycznie, ale wtedy reguły działają dopiero po starcie. Silnik gry może dobrać wielkość puli pamięci już przy starcie, więc późniejsze zwolnienie VRAM nie gwarantuje większej puli ani FPS." => "Games started outside the app are still detected, but then rules act only after the start. A game engine may size its memory pool at startup, so freeing VRAM later does not guarantee a larger pool or more FPS.",
        "Informacja" => "Info",
        "Jasny" => "Light",
        "Jednostka systemd użytkownika lub systemu. Optimizer przywróci tylko instancję, którą sam zatrzymał." => "A user or system systemd unit. Optimizer restores only an instance it stopped itself.",
        "Jego reguły zostaną usunięte. Aktywny stanie się preset bazowy. Zmiana zacznie obowiązywać po zapisaniu." => "Its rules will be removed. The base preset becomes active. The change takes effect after saving.",
        "Jeszcze nie było sesji z regułami." => "No session with rules yet.",
        "Jądro" => "Kernel",
        "Język" => "Language",
        "Kompozytor i powłoka pulpitu" => "Compositor and desktop shell",
        "Kopiuj" => "Copy",
        "Kopiuj raport" => "Copy report",
        "Launcher zakończył się bez procesu korzystającego z GPU. Mógł wygasnąć przed startem gry albo gra działa na innym komputerze." => "The launcher exited without a GPU process. It may have expired before the game started, or the game runs on another computer.",
        "Launchery i środowiska gier" => "Launchers and game runtimes",
        "Limit przygotowania startu" => "Launch preparation limit",
        "Lutris · Konfiguracja → Opcje systemu → Skrypt przed uruchomieniem" => "Lutris · Configure → System options → Pre-launch script",
        "Maksymalizuj" => "Maximize",
        "Minimalizuj" => "Minimize",
        "Monitoruje procesy także po zamknięciu panelu." => "Monitors processes even when the window is closed.",
        "Motyw" => "Theme",
        "Na podstawie użycia VRAM i wykrytych wpisów Steam lub Lutris." => "Based on VRAM use and recognized Steam or Lutris entries.",
        "Nawigacja" => "Navigation",
        "Nazwa" => "Name",
        "Nazwa pliku wykonywalnego" => "Executable name",
        "Nazwa presetu" => "Preset name",
        "Nazwa programu lub usługi, np. discord" => "Program or service name, e.g. discord",
        "Nie udało się odczytać danych systemowych." => "Could not read system information.",
        "Nie udało się otworzyć domyślnej przeglądarki." => "Could not open the default browser.",
        "Nie udało się przywrócić usług" => "Could not restore services",
        "Nie udało się ustalić ścieżki aplikacji." => "Could not determine the app path.",
        "Nie znaleziono zainstalowanych gier Steam." => "No installed Steam games found.",
        "Nie znaleziono zainstalowanych wpisów Lutris." => "No installed Lutris entries found.",
        "Niedostępna" => "Unavailable",
        "Niedostępne" => "Unavailable",
        "Nowy preset własny" => "New custom preset",
        "O aplikacji" => "About",
        "Obliczenia" => "Compute",
        "Odczytywanie stanu watchera…" => "Reading watcher status…",
        "Okno" => "Window",
        "Optimizer tylko monitoruje ten proces." => "Optimizer only monitors this process.",
        "Optimizer zatrzymał ten proces zgodnie z regułą." => "Optimizer stopped this process according to a rule.",
        "Optymalizacja" => "Optimizing",
        "Ostatnia minuta" => "Last minute",
        "Ostatnie 15 min" => "Last 15 min",
        "Ostatnie 5 min" => "Last 5 min",
        "Ostrzeżenie" => "Warning",
        "Otwórz panel" => "Open dashboard",
        "Pamięć GPU i procesy" => "GPU memory and processes",
        "Pamięć zarezerwowana przez sterownik" => "Memory reserved by the driver",
        "Pełna ścieżka do pliku" => "Full executable path",
        "Pełna ścieżka do programu" => "Full program path",
        "Po przywróceniu" => "After restore",
        "Podaj pełną nazwę jednostki, np. plasmazones.service." => "Enter the full unit name, e.g. plasmazones.service.",
        "Pokazuj sugestie" => "Show suggestions",
        "Pomiar wolnej i zajętej pamięci przed regułami, po zakończeniu celów, przy starcie VIP i po przywróceniu, z wynikami akcji." => "Free and used memory before rules, after targets exit, at VIP start and after restore, with action results.",
        "Pominięto" => "Skipped",
        "Pominięto · aktywny preset nie obejmuje tej klasy programów" => "Skipped · the active preset does not include this class of programs",
        "Pominięto · preset Manual czeka na Twoje polecenie" => "Skipped · the Manual preset waits for your command",
        "Pominięto · w Regułach wyłączono traktowanie źródła „" => "Skipped · treating “",
        "Poniżej progu" => "Below threshold",
        "Powiadom" => "Notify",
        "Powiadom, jeśli działa" => "Notify if running",
        "Powiadomienie" => "Notice",
        "Pozostaw" => "Keep",
        "Proces" => "Process",
        "Proces gry" => "Game process",
        "Proces lub PID" => "Process or PID",
        "Proces z bieżącego pomiaru" => "Process from the current sample",
        "Procesy" => "Processes",
        "Procesy GPU" => "GPU processes",
        "Program produkcyjny" => "Production app",
        "Przebieg optymalizacji" => "Optimization runs",
        "Przed regułami" => "Before rules",
        "Przygotowany start" => "Prepared launch",
        "Przygotuj VRAM i uruchom" => "Prepare VRAM and launch",
        "Przygotuj i uruchom" => "Prepare and launch",
        "Przykładowe odnośniki do zgłoszeń i rozmów o projekcie." => "Example links for reporting issues and discussing the project.",
        "Przywróć" => "Restore",
        "Raport diagnostyczny" => "Diagnostic report",
        "Raport skopiowany." => "Report copied.",
        "Reguła" => "Rule",
        "Reguły" => "Rules",
        "Renderowanie, montaż, grafika i obliczenia GPU." => "Rendering, editing, graphics and GPU compute.",
        "Rezerwa sterownika" => "Driver reserved",
        "Rozpoznaje gry linuksowe i działające przez Protona." => "Recognizes native Linux games and games running in Proton.",
        "Rozpoznaje uruchomiony wpis po tytule przekazanym przez Lutris." => "Recognizes the launched entry by the title passed by Lutris.",
        "Sesja" => "Session",
        "Sesja ręczna" => "Manual session",
        "Sesja, systemd i D-Bus" => "Session, systemd and D-Bus",
        "Sieć" => "Network",
        "Skopiowano" => "Copied",
        "Stan" => "Status",
        "Steam · Właściwości gry → Opcje uruchamiania" => "Steam · Game properties → Launch options",
        "Steam, Proton, Lutris i rozpoznane gry." => "Steam, Proton, Lutris and recognized games.",
        "Stosuje zaakceptowane reguły aktywnego presetu, czeka na zakończenie celów i odczyt pamięci, potem uruchamia wybrany wpis." => "Applies the active preset's accepted rules, waits for targets to exit and for a memory reading, then starts the selected entry.",
        "Streaming i zdalny pulpit" => "Streaming and remote desktop",
        "Sugestia" => "Suggestion",
        "Sugestie, wygląd i uruchamianie aplikacji." => "Suggestions, appearance, and startup.",
        "Sunshine, Moonlight, Parsec i podobne nie są zamykane." => "Sunshine, Moonlight, Parsec and similar are never closed.",
        "System" => "Operating system",
        "Szukaj gry lub aplikacji" => "Find a game or app",
        "Szukaj procesu" => "Search processes",
        "Szukaj w sugestiach" => "Search suggestions",
        "Teraz" => "Now",
        "Teraz chronione" => "Protected right now",
        "Trwa" => "Active",
        "Twoja reguła" => "your rule",
        "Twoje wyjątki" => "Your exceptions",
        "Twój wyjątek" => "your exception",
        "Zapisany preset chroni te procesy i usługi przed zatrzymaniem." => "The saved preset protects these processes and services from being stopped.",
        "Tylko odczyt" => "Read only",
        "Typ" => "Type",
        "Tytuł wpisu Lutris" => "Lutris entry title",
        "Upłynął limit czasu. Uruchomiono mimo niezakończonych celów." => "The time limit passed. Launched although some targets had not exited.",
        "Uruchamia Optimizer w zasobniku systemowym." => "Starts Optimizer in the system tray.",
        "Uruchamiaj po zalogowaniu" => "Start on sign-in",
        "Uruchamianie" => "Starting",
        "Uruchomiono" => "Launched",
        "Uruchomiono · czekam na proces gry" => "Launched · waiting for the game process",
        "Uruchomiony program" => "Launched program",
        "Ustaw 0, aby wyłączyć powiadomienie." => "Set to 0 to turn off the alert.",
        "Ustawienia" => "Settings",
        "Usunąć preset „" => "Remove preset “",
        "Usunąć regułę?" => "Remove rule?",
        "Usuń" => "Remove",
        "Usuń preset" => "Remove preset",
        "Usuń regułę" => "Remove rule",
        "Usuń wyjątek " => "Remove exception ",
        "Usługa systemowa" => "System service",
        "Usługa użytkownika" => "User service",
        "Usługi i zdarzenia" => "Services & events",
        "Usługi systemd" => "systemd services",
        "Usługi systemd pod zarządem oraz zdarzenia watchera." => "Managed systemd services and watcher events.",
        "Usługi z regułą w aktywnym presecie oraz usługi zatrzymane przez Optimizer, które czekają na przywrócenie." => "Services with a rule in the active preset and services stopped by Optimizer that wait to be restored.",
        "Utwórz" => "Create",
        "Użyj Ctrl+C, aby skopiować zaznaczony raport." => "Press Ctrl+C to copy the selected report.",
        "Użytkownika" => "User",
        "VIP po 15 s" => "VIP after 15 s",
        "VIP wystartował" => "VIP started",
        "VIP z aktywnym presetem · " => "VIP with active preset · ",
        "VIP z aktywnym presetem · własna reguła VIP" => "VIP with active preset · custom VIP rule",
        "VIP · przygotowane uruchomienie" => "VIP · prepared launch",
        "W Lutris włącz też „Czekaj na zakończenie skryptu przed uruchomieniem”. Polecenie czeka najwyżej na limit przygotowania, a gdy Optimizer nie działa, kończy się natychmiast. Etykietę możesz nadać opcją --label \"Nazwa\"." => "In Lutris also turn on “Wait for pre-launch script completion”. The command waits at most for the preparation limit and exits immediately when Optimizer is not running. You can set a label with --label \"Name\".",
        "Watcher aktywny" => "Watcher online",
        "Watcher wyłączony" => "Watcher off",
        "Wbudowane" => "Built-in",
        "Wersja" => "Version",
        "Wersja, diagnostyka i zgłaszanie błędów." => "Version, diagnostics, and issue reporting.",
        "Wolny" => "Free",
        "Wolny VRAM" => "Free VRAM",
        "Wpis Lutris" => "Lutris entry",
        "Wpisz dokładny tytuł Lutris lub nazwę pliku bez ścieżki." => "Enter an exact Lutris title or an executable name without a path.",
        "Wszystkie stany" => "All statuses",
        "Wszystkie zdarzenia" => "All events",
        "Wybierz" => "Browse",
        "Wybierz dokładny plik wykonywalny aplikacji." => "Select the app’s exact executable.",
        "Wybierz plik wykonywalny" => "Choose executable",
        "Wybierz plik wykonywalny albo podaj pełną ścieżkę." => "Choose an executable or enter its full path.",
        "Wybierz proces…" => "Select process…",
        "Wybierz program do uruchomienia" => "Choose a program to launch",
        "Wygląd i język" => "Appearance and language",
        "Wyklucz" => "Exclude",
        "Wykluczony" => "Excluded",
        "Wykonano" => "Success",
        "Wykryte procesy" => "Detected processes",
        "Wykryte sesje" => "Detected sessions",
        "Wykryto" => "Detected",
        "Wykryty" => "Detected",
        "Wykryty proces uruchomił optymalizację." => "This detected process triggered optimization.",
        "Wykrywaj " => "Detect ",
        "Wykrywaj gry Steam" => "Detect Steam games",
        "Wykrywaj sesje Lutris" => "Detect Lutris sessions",
        "Własny" => "Custom",
        "Włącz tryb ręczny" => "Start manual session",
        "Z " => "Of ",
        "Zajęty" => "Used",
        "Zajęty VRAM" => "Used VRAM",
        "Zakończ" => "Quit",
        "Zakończ i przywróć usługi" => "Quit and restore services",
        "Zakończ tryb ręczny" => "End manual session",
        "Zakończone sesje" => "Ended sessions",
        "Zakończyć watchera?" => "Quit the watcher?",
        "Zamknij" => "Close",
        "Zamknij do zasobnika" => "Close to tray",
        "Zamknięcie może przerwać pracę i spowodować utratę niezapisanych zmian." => "Closing the app can interrupt work and discard unsaved changes.",
        "Zamykam cele reguł…" => "Closing rule targets…",
        "Zapisz zmiany" => "Save changes",
        "Zasoby" => "Resources",
        "Zastosuj" => "Apply",
        "Zatrzymaj i przywróć" => "Stop and restore",
        "Zatrzymana" => "Stopped",
        "Zatrzymana przez Optimizer" => "Stopped by Optimizer",
        "Zatrzymane" => "Stopped",
        "Zatrzymanie usługi systemowej wymaga uprawnień systemd. Brak uprawnień zostanie pokazany w przebiegu sesji." => "Stopping a system service needs systemd permissions. A denial is shown in the session run.",
        "Zawsze" => "Always",
        "Zaznaczono polecenie. Skopiuj je skrótem Ctrl+C." => "The command is selected. Copy it with Ctrl+C.",
        "Zgłoszenia i społeczność" => "Issues and community",
        "Zmiana wolnego" => "Free change",
        "Zmiana zacznie obowiązywać po zapisaniu reguł." => "The change takes effect after saving rules.",
        "Zmiany zapisane." => "Changes saved.",
        "Zużycie GPU" => "GPU memory use",
        "Zużycie VRAM" => "VRAM usage",
        "Zużycie VRAM w czasie" => "VRAM usage over time",
        "Zwiń lub rozwiń pasek boczny" => "Toggle sidebar",
        "brak danych GPU" => "no GPU data",
        "brak uprawnień" => "permission denied",
        "brak ścieżki pliku" => "no executable path",
        "błąd" => "failed",
        "całości" => "of total",
        "chroniony" => "protected",
        "drzewo procesów VIP" => "VIP process tree",
        "edytor lub dokumenty" => "editor or documents",
        "gra lub klient używa GPU" => "game or client uses the GPU",
        "historia: " => "history: ",
        "inna" => "other",
        "jeszcze działają" => "still running",
        "kilka niezależnych instancji" => "several independent instances",
        "komunikacja lub muzyka" => "chat or music",
        "launcher bez procesu GPU" => "launcher, no GPU process yet",
        "launcher lub środowisko gry" => "launcher or game runtime",
        "możliwe niezapisane dane" => "may hold unsaved work",
        "możliwy zdalny renderer" => "possibly a remote renderer",
        "nie działała" => "was not running",
        "nie wiadomo, czy jest na pierwszym planie" => "foreground state unknown",
        "nie zakończył się w 10 s" => "did not exit within 10 s",
        "niedostępna" => "unavailable",
        "niejednoznaczny proces" => "ambiguous process",
        "nieznana aplikacja" => "unknown app",
        "pominięto" => "skipped",
        "ponawiam" => "retrying",
        "poniżej progu presetu" => "below the preset threshold",
        "powiadomiono" => "notified",
        "proces innego użytkownika" => "another user's process",
        "proces systemowy lub sesji" => "system or session process",
        "program produkcyjny" => "production app",
        "przeglądarka" => "browser",
        "przewidywana oszczędność " => "expected saving ",
        "przywrócono" => "restored",
        "streaming lub zdalny pulpit" => "streaming or remote desktop",
        "systemowa" => "system",
        "usługa systemowa" => "system service",
        "usługa systemowa · wymaga uprawnień" => "system service · needs permission",
        "usługa użytkownika" => "user service",
        "usługa wraca po sesji" => "service returns after the session",
        "użytkownika" => "user",
        "wykluczony przez Ciebie" => "excluded by you",
        "wysłano prośbę o zamknięcie" => "exit requested",
        "zakończone" => "done",
        "zakończony" => "exited",
        "zatrzymano" => "stopped",
        "zmieniona przez użytkownika" => "changed by the user",
        "śr. " => "avg ",
        "Źródło" => "Source",
        "” jako VIP" => "” as VIP is turned off in Rules",
        _ => text,
    }
}

pub(crate) fn source<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "steam" => "Steam",
        "lutris" => "Lutris",
        "game" => lang.t("Proces gry"),
        "productive" => lang.t("Program produkcyjny"),
        "launched" => lang.t("Uruchomiony program"),
        "process" => lang.t("Reguła VIP"),
        _ => value,
    }
}

pub(crate) fn phase<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "launcher" => lang.t("launcher bez procesu GPU"),
        "rendering" => lang.t("gra lub klient używa GPU"),
        "remote" => lang.t("możliwy zdalny renderer"),
        _ => value,
    }
}

pub(crate) fn measurement<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "beforeRules" => lang.t("Przed regułami"),
        "targetsDone" => lang.t("Cele zakończone"),
        "ready" => lang.t("Gotowe do startu"),
        "launched" => lang.t("Uruchomiono"),
        "vipStarted" => lang.t("VIP wystartował"),
        "vipSettled" => lang.t("VIP po 15 s"),
        "restored" => lang.t("Po przywróceniu"),
        _ => value,
    }
}

pub(crate) fn outcome<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "requested" => lang.t("wysłano prośbę o zamknięcie"),
        "exited" => lang.t("zakończony"),
        "noExit" => lang.t("nie zakończył się w 10 s"),
        "skipped" => lang.t("pominięto"),
        "protected" => lang.t("chroniony"),
        "denied" => lang.t("brak uprawnień"),
        "notified" => lang.t("powiadomiono"),
        "stopped" => lang.t("zatrzymano"),
        "restored" => lang.t("przywrócono"),
        "failed" => lang.t("błąd"),
        "retrying" => lang.t("ponawiam"),
        "notRunning" => lang.t("nie działała"),
        "unavailable" => lang.t("niedostępna"),
        "changedByUser" => lang.t("zmieniona przez użytkownika"),
        "ambiguous" => lang.t("niejednoznaczny proces"),
        _ => value,
    }
}

pub(crate) fn action<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "close" => lang.t("Zamknij"),
        "notify" => lang.t("Powiadom"),
        "stopRestore" => lang.t("Zatrzymaj i przywróć"),
        "restore" => lang.t("Przywróć"),
        "keep" => {
            if lang == Lang::En {
                "Keep"
            } else {
                "Pozostaw"
            }
        }
        _ => value,
    }
}

pub(crate) fn protection<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "critical" => lang.t("proces systemowy lub sesji"),
        "vipTree" => lang.t("drzewo procesów VIP"),
        "streaming" => lang.t("streaming lub zdalny pulpit"),
        "exception" => lang.t("Twój wyjątek"),
        "otherUser" => lang.t("proces innego użytkownika"),
        "launcher" => lang.t("launcher lub środowisko gry"),
        _ => value,
    }
}

pub(crate) fn candidate_reason<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "explicitRule" => lang.t("Twoja reguła"),
        "profileKeeps" => lang.t("profil sugestii zachowuje ten rodzaj programów"),
        "notRestorable" => lang.t("usługi nie da się bezpiecznie zatrzymać i przywrócić"),
        "userExcluded" => lang.t("wykluczony przez Ciebie"),
        "belowThreshold" => lang.t("poniżej progu presetu"),
        "unsavedRisk" => lang.t("możliwe niezapisane dane"),
        "serviceRestorable" => lang.t("usługa wraca po sesji"),
        "needsPermission" => lang.t("usługa systemowa · wymaga uprawnień"),
        "noPath" => lang.t("brak ścieżki pliku"),
        "ambiguous" => lang.t("kilka niezależnych instancji"),
        "unknownApp" => lang.t("nieznana aplikacja"),
        "foregroundUnknown" => lang.t("nie wiadomo, czy jest na pierwszym planie"),
        _ => protection(lang, value),
    }
}

pub(crate) fn role<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "streaming" => lang.t("streaming"),
        "productive" => lang.t("program produkcyjny"),
        "browser" => lang.t("przeglądarka"),
        "editor" => lang.t("edytor lub dokumenty"),
        "communication" => lang.t("komunikacja lub muzyka"),
        "other" => lang.t("inna"),
        _ => value,
    }
}

pub(crate) fn protection_group<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "desktop" => lang.t("Kompozytor i powłoka pulpitu"),
        "session" => lang.t("Sesja, systemd i D-Bus"),
        "audio" => lang.t("Dźwięk"),
        "network" => lang.t("Sieć"),
        "launchers" => lang.t("Launchery i środowiska gier"),
        "optimizer" => "Dynamic VRAM Optimizer",
        _ => value,
    }
}

pub(crate) fn status<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "readonly" => lang.t("Tylko odczyt"),
        "stopped" => lang.t("Zatrzymane"),
        "vip" => "VIP",
        _ => value,
    }
}

pub(crate) fn process_kind<'a>(lang: Lang, value: &'a str) -> &'a str {
    match value {
        "graphics" => lang.t("Grafika"),
        "compute" => lang.t("Obliczenia"),
        "both" => lang.t("Grafika i obliczenia"),
        "" => "—",
        _ => value,
    }
}

pub(crate) fn reason(lang: Lang, reason: &str, from: &str) -> String {
    match reason {
        "profile" => lang.t("VIP z aktywnym presetem · własna reguła VIP").into(),
        "presetSource" => format!(
            "{}{}",
            lang.t("VIP z aktywnym presetem · "),
            source(lang, from)
        ),
        "prepared" => lang.t("VIP · przygotowane uruchomienie").into(),
        "manualPreset" => lang
            .t("Pominięto · preset Manual czeka na Twoje polecenie")
            .into(),
        "sourceDisabled" => format!(
            "{}{}{}",
            lang.t("Pominięto · w Regułach wyłączono traktowanie źródła „"),
            source(lang, from),
            lang.t("” jako VIP")
        ),
        "presetClass" => lang
            .t("Pominięto · aktywny preset nie obejmuje tej klasy programów")
            .into(),
        _ => reason.into(),
    }
}

pub(crate) fn rule_action(lang: Lang, key: &str) -> &str {
    match key {
        "keep" => {
            if lang == Lang::En {
                "Keep running"
            } else {
                "Pozostaw"
            }
        }
        "notify" => lang.t("Powiadom, jeśli działa"),
        _ => action(lang, key),
    }
}

pub(crate) fn mib(lang: Lang, value: Option<i64>) -> String {
    let Some(value) = value else {
        return "—".into();
    };
    let digits = value.unsigned_abs().to_string();
    let mut formatted = String::new();
    if value < 0 {
        formatted.push('-');
    }
    for (index, digit) in digits.bytes().enumerate() {
        if index != 0 && (digits.len() - index) % 3 == 0 && (lang == Lang::En || digits.len() >= 5)
        {
            formatted.push(if lang == Lang::En { ',' } else { '\u{a0}' });
        }
        formatted.push(char::from(digit));
    }
    format!("{formatted} MiB")
}

pub(crate) fn one_decimal(lang: Lang, value: f64) -> String {
    let number = format!("{value:.1}");
    if lang == Lang::Pl {
        number.replace('.', ",")
    } else {
        number
    }
}

pub(crate) fn gib(lang: Lang, mib: u64) -> String {
    format!("{} GiB", one_decimal(lang, mib as f64 / 1024.0))
}

pub(crate) fn seconds(lang: Lang, ms: u64) -> String {
    let digits = one_decimal(lang, ms as f64 / 1000.0);
    let digits = digits
        .strip_suffix(if lang == Lang::Pl { ",0" } else { ".0" })
        .unwrap_or(&digits);
    format!("{digits} s")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measurement_labels_and_memory_are_localized() {
        assert_eq!(measurement(Lang::Pl, "beforeRules"), "Przed regułami");
        assert_eq!(measurement(Lang::En, "restored"), "After restore");
        assert_eq!(mib(Lang::En, Some(-24_576)), "-24,576 MiB");
        assert_eq!(mib(Lang::Pl, Some(24_576)), "24\u{a0}576 MiB");
        assert_eq!(mib(Lang::Pl, None), "—");
        assert_eq!(gib(Lang::Pl, 1536), "1,5 GiB");
        assert_eq!(
            reason(Lang::En, "sourceDisabled", "lutris"),
            "Skipped · treating “Lutris” as VIP is turned off in Rules"
        );
    }
}
