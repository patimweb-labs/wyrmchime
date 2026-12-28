# Abnahme von Wyrmchime 0.3.2-rc.1

**Stand für den Testbetrieb unter Linux.** Die Freigabe für alle Plattformen ist noch offen. Ausgangspunkt war `e5eb165` mit den bereits lokal geänderten Profilen und dem Mikrofonassistenten. Das Paket ist lokal gebaut. Es wurde kein Tag veröffentlicht und kein Produktivserver aktualisiert.

## Ergebnisse

| Prüfung | Ergebnis |
| --- | --- |
| Rust 1.100, Linux x86_64 | Formatierung, Clippy mit Warnungen als Fehler und optimierter Build bestanden |
| Automatisierte Tests | 79 reguläre Tests und 6 separat gestartete Sondertests bestanden |
| Chat und Dateien | Der Server lehnt falsche Räume und veraltete Empfänger-IDs ab. Tests decken unter anderem Privatnachrichten, Uploads, Rechte und die Wiederverwendung einer Teilnehmernummer ab |
| Chromium mit lokalem Server | Anmeldung, Raumwechsel, Wechsel vom Raum zu einer Person und zurück, Löschen der Entwürfe und Nachricht mit Serverantwort bestanden. Nach einem Verbindungsabbruch bleibt der Entwurf für den Raum stehen, der für eine Person nicht. Eine unterwegs verlorene Nachricht wird angezeigt und genau einmal nachgesendet |
| Audio und Video | SDL mit künstlichem Signal, X11-Aufnahme, Wiedergabe einer erzeugten H.264-Datei mit Ton und Sprung im Video bestanden |
| Paketverlust | Decoder mit 1, 5, 10 und 20 Prozent simuliertem Verlust, variablen Laufzeiten und einem Verzögerungsschub erholt sich. Geprüft wurden endliche Werte und die Rückkehr eines messbaren Signals |
| Betrieb | 64 Teilnehmer in einem Raum, 100 Raumwechsel in rund 20 Sekunden, zehn Gastverbindungen und zehn Ein- und Ausschaltvorgänge für die Freigabe bestanden. Der Lasttest schaltet die Freigabe auf Protokollebene |
| Neustart | Die App kam nach Neustart des lokalen Servers wieder in die Taverne. Nach Beenden und erneutem Start war das Fenster 888 × 633 Pixel groß und lag wieder bei 120, 90. Eine gespeicherte Position außerhalb des Bildschirms wird in die Mitte korrigiert |
| Oberfläche | Anmeldung mit 360 × 600 Pixeln in allen zwölf Sprachen, Anmeldung und Mikrofoneinstellungen bei 125, 150 und 200 Prozent sowie Wechsel in den Kompaktmodus in Xvfb geprüft |
| Installation | Leeres Linux-Benutzerverzeichnis und anschließender Paketwechsel von der lokal installierten Vorgängerversion auf den Kandidaten. Geräteschlüssel, Name, Verstärkung und Sprachschwelle blieben erhalten. Die Signaturprüfung wurde separat mit Testschlüsseln geprüft |
| Server | Docker Compose-Konfiguration geprüft. Image mit Podman gebaut und zweimal mit demselben temporären Volume, schreibgeschütztem Root-Dateisystem und ohne zusätzliche Fähigkeiten gestartet. Einladung blieb identisch. Warnungen über ungenutzte Abhängigkeiten betrafen den leeren Platzhalter beim Vorbauen der Bibliotheken |
| Sicherung | Integrationstest mit verschlüsselter Kopie, falschem und richtigem Passwort sowie Neustart aus der wiederhergestellten Kopie bestanden |
| Alte und neue Version | App 0.3.1 am neuen Server und neue App am Server 0.3.1: Verbinden, Raumwechsel und Chat bestanden |
| Externe Vorschauen | Vorhandener Test mit drei öffentlichen Seiten bestanden |

## Ressourcen und Langzeitlauf

Die Stichprobe unter Xvfb mit Softwaregrafik lief jeweils fünf Sekunden bei stummem Mikrofon. Die CPU-Angabe bezieht sich auf einen logischen Kern. Die Werte hängen von Rechner und Grafiktreiber ab.

| Fenster | CPU | Arbeitsspeicher (RSS) |
| --- | ---: | ---: |
| Raum | 13,8 % | 165 MiB |
| Kompakt | 2,6 % | 162 MiB |
| Ausgeblendet | 4,8 % | 165 MiB |

Vor der letzten Änderung lagen die fünf Sekunden im ausgeblendeten Zustand bei 13,8 %. Im kurzen Raumwechseltest lag der Server zwischen 47.348 und 47.524 KiB RSS.

Der achtstündige Test läuft separat unter dem einmaligen Benutzerdienst `wyrmchime-abnahme-8h.service`. Sein Protokoll liegt lokal in `dist/abnahme-8h.log`. Er begann vor der Änderung der Versionsnummer und den abschließenden UI-Korrekturen mit dem hier geprüften Servercode. Er prüft Raumwechsel, neue Gäste und Freigabezustände. Als bestanden gilt er erst, wenn im Protokoll am Ende `test result: ok` steht. Ein Beenden der Benutzersitzung oder ein Neustart kann den Lauf unterbrechen.

## Noch offen vor einer stabilen Freigabe

- [ ] Ende des achtstündigen Laufs und Speicherentwicklung kontrollieren.
- [ ] Windows, macOS auf Intel und Apple Silicon sowie Linux unter Wayland auf echten Systemen installieren und testen. Den signierten Updatepfad mit veröffentlichten Paketen prüfen.
- [ ] Zwei Personen mit echten Headsets, offenen Lautsprechern, Bluetooth und Tastaturgeräuschen testen. Stummschaltung, Flüstern, Musik, Bildschirmfreigabe und Verständlichkeit bei schlechter Verbindung gemeinsam prüfen.
- [ ] Während einer Übertragung ein Gerät abziehen, wiederanschließen und erneut versuchen. Prüfen, dass das Mikrofon stumm bleibt. Standby, WLAN-Wechsel und Rückkehr in den Raum auf realen Geräten prüfen.
- [ ] Drei Sondertests benötigen weitere Voraussetzungen. Dazu gehören die globale Taste mit Zugriff auf /dev/uinput, die Hintergrundfreistellung mit Personenfoto sowie die Mitschrift mit Modell und Sprachprobe.
- [ ] Docker Compose auf einem frischen Docker-Host, das Abhängigkeitsaudit und die plattformübergreifenden CI-Jobs prüfen. Die lokale Containerprüfung lief mit Podman.

## Wiederholen

```bash
cargo fmt --check
./build.sh clippy --all-targets -- -D warnings
./build.sh test
./build.sh build --release
SDL_AUDIODRIVER=disk ./build.sh test --test devices -- --ignored
xvfb-run -a env -u WAYLAND_DISPLAY ./build.sh test --lib virtual_display -- --ignored
WYRMCHIME_VIDEO=/pfad/zum/test.mp4 ./build.sh test --lib plays_and_jumps -- --ignored
./build.sh test --lib real_pages -- --ignored
./build.sh test --test session browser_draft_switch -- --ignored
./build.sh test --test session browser_features -- --ignored
./build.sh test --test session session_endurance -- --ignored --nocapture
WYRMCHIME_SOAK_SECONDS=28800 ./build.sh test --test session session_endurance -- --ignored --nocapture
```

`browser_features` spielt mit zwei Personen die Funktionen des Web-Clients durch. Mitschrift, GIF-Suche und die Antwort auf eine Sicherung werden dabei eingespielt, weil der Testserver sie nicht anbietet. `WC_SHOTS` nennt einen Ordner für Bildschirmfotos.

Die Browsertests benötigen Node mit Playwright und Chromium. Optional gibt `WC_CHROMIUM` den Pfad zur ausführbaren Datei an. Für den Medientest eignet sich ein vier Sekunden langes MP4 mit H.264, 30 Bildern pro Sekunde und AAC-Ton. Der Vorschautest ruft externe Testseiten auf.

## Manuelle Prüfschritte für die Profile

1. Mit einem temporären `WYRMCHIME_PROFILE` und einer eigenen Testeinladung starten. Ohne gespeicherte Favoriten und mit einer alten settings.json muss die Anmeldung funktionieren.
2. Zwei Serverprofile mit verschiedenen Symbolen, Anzeigenamen, Eingabegeräten und Push-to-Talk-Einstellungen speichern. App neu starten. Profil öffnen und die Felder vor dem Verbinden vergleichen. Einträge sind lokale Momentaufnahmen. Geräteidentität und Berechtigungen bleiben gleich.
3. Den gleichen Profilnamen nochmals eingeben. Nur über **Profil ersetzen** aktualisieren. Beim Löschen müssen Papierkorb und Haken betätigt werden. Die Einladungsdatei muss bestehen bleiben.
4. Unter **Einstellungen → Mikrofon** den Assistenten starten. Ruhe und normale Sprache je 2,5 Sekunden messen. Jede Messung verwirft 0,5 Sekunden Anlaufzeit und bewertet dann Pegel und Spitzen von 200 Blöcken. Empfehlung prüfen. Mit Push-to-Talk darf sich nur die Verstärkung ändern.
5. Mit Stille, übersteuertem Eingang und abgezogenem Mikrofon wiederholen. Keine ungültigen Empfehlungen übernehmen. Abbrechen, Schließen und einen Wechsel der Sprache vor dem Speichern testen. Auch nach Neustart müssen die zuletzt bestätigten Audiowerte gelten.
6. Im Gespräch mit zwei Geräten prüfen, ob während der Messung weder Mikrofon noch Soundboard gesendet werden. Das Mikrofon bleibt danach stumm. Nach dem Test kann das Soundboard wieder laufen.
7. Login, Profile, Assistent und Chat bei 360 × 600 sowie normaler Breite prüfen. Die Desktop-Texte liegen in allen zwölf Sprachspalten vor.
