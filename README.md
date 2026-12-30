# Wyrmchime

Selbst gehosteter Sprach- und Videochat für die Spielrunde. Server und Desktopclient stecken in einem Rust-Programm für Windows, macOS und Linux. Wer nichts installieren will, kommt per Einladungslink mit dem Browser dazu. Der Server braucht nur einen einzigen Port und nimmt bis zu 64 Verbindungen an.

![Raum mit Chat und Würfeln](docs/main.png)

| Beitreten | Bildschirm teilen | Kompakt | Handy |
| --- | --- | --- | --- |
| ![Beitreten](docs/login.png) | ![Bildschirm teilen](docs/share.png) | ![Kompakt](docs/compact.png) | ![Handy](docs/handy.png) |

- **Sprache:** Räume mit Rollen, Echofilter, einstellbaren Mikrofonfiltern und Lautstärke pro Person.
- **Video:** Webcams und Bildschirmfreigabe als H.264. Wer nicht zuschaut, bekommt auch keine Daten. Auf Wunsch sitzt die eigene Kamera wie im Stream in einer Ecke der Freigabe.
- **Hintergründe:** unscharf, eigene Bilder oder freigestellt. Gerechnet wird auf dem eigenen Rechner.
- **Chat:** Raum- und Direktnachrichten, Dateien, Bilder, GIFs, Videos (MP4 mit H.264), Vorschau für Links, Emojis, Reaktionen und Effekte.
- **Mitschrift mit Namen:** Das Sprachmodell läuft auf dem Server. Jede Stimme kommt einzeln an, deshalb steht der richtige Name an jeder Zeile. Mitgeschrieben wird nur, wer zustimmt. Starten dürfen sie Admins und Personen mit dem Recht „Mitschrift erlauben“, und es läuft immer nur eine auf dem Server.
- **Sprachen:** Deutsch, Englisch, Französisch, Spanisch, Italienisch, Portugiesisch, Niederländisch, Polnisch, Tschechisch, Rumänisch, Schwedisch und Ukrainisch.
- **Designs:** Wyrmchime, Königreich, Ödland und Blutpakt, jeweils mit eigenen Farben, Knöpfen, Rahmen, Schrift und Mauszeigern. Umschalten geht in den Einstellungen unter **Allgemein**. Dort lassen sich für jedes Design auch eigene Mauszeiger als PNG oder CUR auswählen.
- **Kompaktes Fenster** fürs Spielen, bei jeder Breite erreichbar.

## Installieren

| System | Datei | So geht es |
| --- | --- | --- |
| Windows | [Setup](https://github.com/patimweb-labs/wyrmchime/releases/latest/download/Wyrmchime-Windows-Setup.exe) | Öffnen und installieren. Beim ersten Mal „Weitere Informationen“ und „Trotzdem ausführen“ wählen |
| macOS | [Apple-Chip](https://github.com/patimweb-labs/wyrmchime/releases/latest/download/Wyrmchime-macOS-Apple.dmg) · [Intel](https://github.com/patimweb-labs/wyrmchime/releases/latest/download/Wyrmchime-macOS-Intel.dmg) | Öffnen und die App auf „Programme“ ziehen. Beim ersten Mal unter Systemeinstellungen → Datenschutz & Sicherheit erlauben |
| Linux | [Ubuntu, Debian](https://github.com/patimweb-labs/wyrmchime/releases/latest/download/Wyrmchime-Linux.deb) · [Fedora](https://github.com/patimweb-labs/wyrmchime/releases/latest/download/Wyrmchime-Linux.rpm) | Doppelklicken und installieren. Ab Ubuntu 24.04 |

**Updates** meldet die App selbst. Ein Klick auf „Jetzt aktualisieren“ lädt die neue Version, prüft ihre Signatur und installiert sie. Wer Wyrmchime schon hat, muss nichts neu installieren.

**Echtheit prüfen.** Ab 0.6.0 hat jedes Release signierte Prüfsummen und einen Herkunftsnachweis. Er zeigt, dass GitHub die Datei aus dem öffentlichen Quelltext gebaut hat:

```bash
gh attestation verify Wyrmchime-Linux.deb --repo patimweb-labs/wyrmchime
```

`SHA256SUMS.sig` ist die Ed25519-Unterschrift unter `SHA256SUMS`, unser öffentlicher Schlüssel ist `e591fcc65af32d3aa5c766b6ecf0c37aaf4972c46d5a982ecda44207af1cb33f`.

## 0.6.1

- Schließt die Schwachstelle RUSTSEC-2026-0740 in der Bibliothek zbus, über die die App unter Linux mit dem Desktop spricht. Sonst ändert sich nichts, 0.6.0 und 0.6.1 verstehen sich.

## 0.6.0

- **Ende-zu-Ende-Verschlüsselung** für alles, was gesagt, geschrieben, gezeigt und geschickt wird, in der App und im Browser. Der Server leitet nur weiter. Einzelheiten und Grenzen stehen unter [Sicherheit](#sicherheit).
- **Alle müssen aktualisieren:** Ältere Versionen und der neue Server verstehen sich nicht. Die App meldet das Update selbst.
- **Sicherheitsnummer:** ein Klick auf einen Namen zeigt sie zum Vergleichen.
- **Mitschrift:** Wer zustimmt, gibt dem Server für diese Zeit den Schlüssel der eigenen Stimme. Die App sagt das vorher deutlich.
- **Linkvorschauen** sind jetzt anfangs aus, weil der Server dafür den Link sehen muss. Einschalten lassen sie sich in den Einstellungen.
- Ältere Nachrichten kann nur lesen, wer damals mit demselben Gerät dabei war.

## 0.5.0

- **Installer:** Setup für Windows ohne Administratorrechte, DMG für macOS, DEB und RPM für Linux.
- **Tray und Autostart:** Wyrmchime hat ein Symbol im Tray (macOS: Menüleiste). Beim Schließen des Fensters läuft die App dort weiter, auch mitten im Gespräch. Über das Symbol öffnest und beendest du sie und schaltest im Raum das Mikrofon um. Beides lässt sich unter **Allgemein** ändern: **Beim Schließen im Tray weiterlaufen** ist anfangs an, **Beim Anmelden starten** ist aus. Ein zweiter Start holt das vorhandene Fenster nach vorn. Fehlt dem Linux-Desktop ein Tray, wie bei GNOME ohne Erweiterung, beendet das Schließen die App wie bisher.

## 0.4.0

Neu sind Serverprofile, ein Mikrofonassistent und ein Web-Client, der fast alles kann, was die App kann. Der [Abnahmebericht](docs/ABNAHME.md) nennt die geprüften Plattformen und die noch offenen Tests.

- Beim Wechsel zwischen privater Nachricht und Raumchat wird der aktuelle Entwurf verworfen. Bricht nur die Verbindung ab, bleibt ein Entwurf für den Raum stehen. Laufende und wartende Uploads des Desktopclients werden beim Raumwechsel abgebrochen. Die zusätzliche Prüfung von Raum und Empfänger auf dem Server setzt aktualisierte Clients und einen aktualisierten Server voraus. Clients vor Version 0.6 können nicht mehr beitreten, weil sie nicht verschlüsseln.
- Eine Nachricht, die der Server vor einem Verbindungsabbruch nicht bestätigt hat, erscheint als **Nicht angekommen** und lässt sich erneut senden oder verwerfen. Von selbst wird nichts wiederholt. Der Web-Client bemerkt einen stummen Server jetzt nach etwa 15 Sekunden.
- Bei Gerätefehlern kannst du **Erneut versuchen** wählen oder in den Einstellungen ein anderes Gerät auswählen. Das Mikrofon bleibt nach dem erneuten Öffnen zunächst stumm.
- Die Desktop-App merkt sich beim normalen Beenden Größe und Position des großen Fensters in `window.json`. Passt die Position nicht mehr auf den Bildschirm, öffnet sich das Fenster in der Mitte. Unter Wayland bestimmt die Fensterverwaltung die Position. Wenn eine gespeicherte Einladung fehlt, wähle sie über das Ordnersymbol neu aus.
- In schmalen Dialogen ersetzt eine Auswahlliste zu lange Reiter. Bei inaktivem Fenster ohne Video oder Overlay wird seltener neu gezeichnet.

## Bauen

Rust 1.100 (wird über `rust-toolchain.toml` gewählt), C++-Compiler und CMake. Beim ersten Bau lädt `sherpa-onnx-sys` seine fertige Laufzeit von GitHub. NASM ist freiwillig und macht die Videokodierung schneller.

- **Linux:** `packaging/linux.sh` legt nach dem Release-Build Programm, Startmenü-Eintrag und Symbol für den eigenen Benutzer an. Gebaut wird mit SDL2 und Opus als Bibliothek. Debian/Ubuntu: `libsdl2-dev libopus-dev`. Für die Bildschirmfreigabe zusätzlich GStreamer (`gst-launch-1.0`) mit den Base- und Good-Plugins, unter Wayland auch mit dem PipeWire-Plugin.
- **macOS:** `brew install opus pkg-config`. `bash packaging/macos.sh` erzeugt nach dem Release-Build ein lokal signiertes App-Paket.
- **Windows:** MSVC Build Tools mit Windows SDK.

```bash
./build.sh build --release        # Linux und macOS
cargo build --release --locked    # Windows
```

Ein Tag wie `v0.2.0`, passend zur Version in `Cargo.toml`, lässt GitHub Actions die Clients für Windows, macOS und Linux bauen, prüfen und als Release bereitstellen. Die App meldet neue Versionen und aktualisiert sich auf Knopfdruck. Dafür fragt sie beim Start und alle sechs Stunden bei GitHub nach, abschaltbar unter **Allgemein**. Installiert wird nur, was mit dem Schlüssel des Projekts signiert ist (`packaging/updateliste.sh`).

`build.sh` findet unter Linux auch Opus und SDL2 ohne Entwicklungspakete. Nur der Server ohne Fenster: `cargo build --release --no-default-features --features transcript --locked`. Ohne `--features transcript` fehlt auch die Mitschrift.

## Server starten

```bash
wyrmchime server 0.0.0.0:7443 einladung.wc
```

Oder im Container:

```bash
cp .env.example .env
mkdir daten && sudo chown 10001:10001 daten
docker compose up -d --build
docker compose cp wyrmchime:/data/einladung.wc .
```

Alle Daten liegen in `daten/`. Bei jedem Push auf `main` bringt `.gitea/workflows/deploy.yml` den Server auf den eigenen Rechner nach `/opt/docker_files/wyrmchime_data`. Die `.env` dort bleibt unverändert.

1. Beim ersten Start entstehen die Einladung `einladung.wc`, der private Schlüssel `einladung.wc.key` und die Datenbank `einladung.wc.sqlite3`. Nur die Einladung wird verteilt, und zwar über einen vertraulichen Kanal.
2. UDP 7443 zum Server weiterleiten. TCP 7443 ist der Web-Client, siehe unten. Der Server hört auf IPv6 und IPv4. Hat die Domain beide Einträge (AAAA und A), nimmt die App den schnelleren Weg.
3. Im Protokoll steht `WYRMCHIME_ADMIN_CODE=WC-…`. Im Client über das Schild-Symbol unter **Einmalcode** einlösen. Danach bist du Inhaber und der Code ist verbraucht.

| Variable | Wirkung |
| --- | --- |
| `WYRMCHIME_SPIELRANG`, `WYRMCHIME_RATSRANG` | Mindestrolle für Spielrunde und Ratssaal: 0 Gast, 1 Mitglied, 2 Moderator, 3 Admin, 4 Inhaber |
| `WYRMCHIME_MITSCHRIFT` | `1` bietet die Mitschrift an. Beim ersten Start werden etwa 670 MB Modell geladen und geprüft. Braucht gut 1 GB Arbeitsspeicher |
| `WYRMCHIME_MODELL` | Ordner mit dem Modell, sonst `modell` neben der Einladung |
| `WYRMCHIME_WEB` | Adresse des Web-Clients für Einladungslinks, sonst die des Servers mit `https`. `0` schaltet ihn aus |
| `WYRMCHIME_SICHERUNGEN` | So viele tägliche Sicherungen bleiben erhalten (7). `0` schaltet sie aus |
| `WYRMCHIME_VERLAUF` | So viele Tage bleiben Nachrichten an einen Raum gespeichert (30). `0` speichert nichts. Private Nachrichten und Dateien stehen nie im Verlauf |
| `WYRMCHIME_VORSCHAU` | `0` schaltet die Vorschau für Links aus |
| `GIPHY_API_KEY` | Schlüssel für die GIF-Suche. Ohne ihn fehlt der Reiter |
| `WYRMCHIME_DATEI_MB`, `WYRMCHIME_DATEIEN_MB` | Größte Datei (100) und Platz für alle zusammen (2000). `0` bei der ersten schaltet Dateien aus |
| `WYRMCHIME_RAM`, `WYRMCHIME_BAU_JOBS` | Grenzen für Speicher und Bau (nur Docker Compose) |
| `WYRMCHIME_PORT` | Nach außen sichtbarer Port (nur Docker Compose) |
| `WYRMCHIME_PROFILE` | Ordner für die Einstellungen des Clients |
| `WYRMCHIME_IDENTITY` | Datei mit dem Geräteschlüssel des Clients |

### Web-Client

Auf TCP 7443 liegt eine Seite für den Browser. Browser geben Mikrofon und Kamera nur über HTTPS frei, davor gehört also ein Proxy wie nginx mit Zertifikat und eingeschalteten WebSockets. Admins erstellen die Links unter **Rechte und Räume → Einladen**. Läuft ein Link ab oder wird er widerrufen, verlieren Gäste, die darüber kamen, den Zugang. Wer eine Rolle bekommen hat, bleibt. Im Browser läuft der Ton über TCP und stockt auf schlechten Leitungen eher als in der App.

Der Web-Client kann fast alles, was die App kann: Würfel, Emojis, GIFs, Effekte, Flüstern, Push-to-Talk, Mikrofonassistent, Klänge, Mitschrift, Moderation, Räume, Einladungen, Protokoll, Sicherung, Designs und Sprachwahl. Diese Unterschiede bleiben:

- Push-to-Talk wirkt nur, solange die Seite aktiv ist.
- Kamerahintergründe und die freigestellte Kamera in der Freigabe gibt es nur in der App.
- Klänge und Einstellungen bleiben im jeweiligen Browser.
- Serverprofile, kompaktes Fenster, Anzeige über dem Spiel und eigene Mauszeiger gibt es nur in der App.

**Auf dem Handy** lässt sich die Seite als App installieren: unter Android mit **Als App installieren**, auf dem iPhone über **Teilen → Zum Home-Bildschirm**, noch vor dem Beitreten. Das iPhone hält Mikrofon und Ton an, sobald die App im Hintergrund ist. Benachrichtigungen kommen nur, solange die App noch läuft.

### Sicherung

Der Server legt jeden Tag eine Kopie von Einladung, Schlüssel und Datenbank in `einladung.wc.sicherungen` ab. Gegen einen Ausfall der Festplatte hilft nur eine Kopie an einem anderen Ort: Der Inhaber lädt sie unter **Rechte und Räume → Sicherung**, verschlüsselt mit einem Passwort. So kommt sie auf einen neuen Server:

```bash
wyrmchime restore wyrmchime-2026-12-27.wcb einladung.wc
```

## Client

`wyrmchime` ohne Argumente öffnet das Fenster. Name, Server und Einladung angeben, dann **Verbinden**. Du landest in der Vorhalle, dort gibt es nur Chat. Erst mit einem Klick auf einen Sprachraum bist du im Gespräch, anfangs mit ausgeschaltetem Mikrofon. **Verlassen** bringt dich zurück in die Vorhalle, **Trennen** beendet die Verbindung. Ein Klick auf einen Namen öffnet Lautstärke, Direktnachricht und, je nach Rolle, die Moderation.

Die Raumliste zeigt, wer wo ist. Moderatoren verschieben Personen, indem sie sie auf einen anderen Raum ziehen. Ein Rechtsklick auf eine Person bietet je nach Rolle Sperren, Rechte, Rolle, Verschieben und Trennen an. Admins legen Räume mit dem Plus an und löschen sie per Rechtsklick. Wer gerade drin ist, kommt dabei in die Vorhalle.

Für Push-to-Talk nimmst du in den Einstellungen eine beliebige Taste oder Maustaste ab der mittleren auf, vorgegeben ist F8. Sie wirkt auch, während ein Spiel aktiv ist: unter Linux, wenn der Benutzer in der Gruppe `input` ist, unter macOS mit erlaubter Eingabeüberwachung. Sonst wirkt sie nur im Wyrmchime-Fenster.

Dateien kommen über die Büroklammer oder durch Hineinziehen in den Chat (unter Wayland nur über die Büroklammer). Links auf YouTube, Vimeo, Twitch und andere öffnen sich auf der jeweiligen Plattform. Eigene Hintergründe liegen in `~/.wyrmchime/hintergruende`.

### Serverprofile und Mikrofonassistent

Unter **Serverprofile** am Anmeldefenster speicherst du für jede Runde einen Namen und ein Symbol zusammen mit der aktuellen Serveradresse, dem Pfad zur Einladung, deinem Anzeigenamen und deinen Audioeinstellungen. Ein Klick auf einen Eintrag lädt die Werte. Erst **Verbinden** baut die Verbindung auf. Zum Aktualisieren gib denselben Profilnamen ein und wähle **Profil ersetzen**. Zum Löschen klicke auf den Papierkorb und bestätige mit dem Haken. Die Einladung bleibt auf dem Rechner.

Die Profile liegen lokal in `settings.json`. Alle verwenden weiterhin denselben Geräteschlüssel. Ein Profilwechsel verändert keine Serverrechte. Um neue Audiowerte in einem bestehenden Profil zu behalten, ersetze es nach der Änderung.

Unter **Einstellungen → Mikrofon → Mikrofon einrichten** wählst du zuerst das Eingabegerät aus. Miss 2,5 Sekunden lang die Umgebung in Ruhe. Starte die zweite Messung und sprich mit normaler Lautstärke. Während der Messung sendet die App kein Audio. In einem Gespräch bleibt das Mikrofon danach stumm, bis du es wieder einschaltest.

**Werte einsetzen** zeigt die Empfehlung in den Reglern. Erst **Übernehmen** speichert sie. Bei Push-to-Talk bleibt die Sprachschwelle unverändert. Bei einem zu schwachen, übersteuerten oder kaum vom Hintergrund unterscheidbaren Signal kannst du die Messung wiederholen.

![Mikrofon und Einrichtungsassistent](docs/audio.png)

### Für die Spielrunde

- **Würfeln:** über den Würfelknopf oder im Chat, zum Beispiel `/w 2w20h1+5` (zwei Würfel, der höhere zählt, plus 5). `/r 2d20` geht auch. Der Server würfelt, ein Ergebnis lässt sich also nicht fälschen.
- **Klänge und Musik:** eigene MP3-, OGG-, FLAC-, WAV- und M4A-Dateien für alle im Raum abspielen.
- **Flüstern:** Person anklicken → **Flüstern**. Andere im Raum und die Mitschrift bekommen nichts davon mit, der Server leitet die Sprache nur weiter.
- **Overlay:** zeigt über dem Spiel, wer spricht (**Einstellungen → Allgemein**). Das Spiel muss im Fenster oder randlos laufen. Unter Wayland bleibt das Fenster nur vorn, wenn die App mit `WAYLAND_DISPLAY= wyrmchime` startet.
- **Video über die Grafikkarte:** im Dialog zum Bildschirmteilen, unter Windows und macOS. Die Karte muss erst ein paar Testbilder richtig kodieren, sonst übernimmt der Prozessor. Unter Linux rechnet immer der Prozessor.

## Sicherheit

**Was geschützt ist**

- **Ende-zu-Ende verschlüsselt** sind Chat, Direktnachrichten, Reaktionen, Sprache, Flüstern, Kamera, Bildschirm und Dateien, in der App und im Browser. Der Server leitet nur weiter, was er nicht lesen kann, auch der gespeicherte Verlauf liegt dort verschlüsselt.
- Jeder Raum ist eine Gruppe nach MLS (RFC 9420). Der Schlüsselaustausch verbindet X25519 mit ML-KEM-768 (X-Wing) und hält damit auch künftigen Quantencomputern stand. Die Schlüssel erneuern sich, sobald jemand kommt oder geht, und zwischendurch von selbst. Wer neu dazukommt, kann Älteres nicht lesen.
- **Sicherheitsnummer:** Ein Klick auf einen Namen zeigt sie. Stimmt sie bei beiden überein, sitzt niemand dazwischen, auch nicht der Server. Meldet sich eine bekannte Person plötzlich mit einem anderen Gerät, warnt die App.
- QUIC mit TLS 1.3 und verpflichtendem hybriden Schlüsselaustausch X25519MLKEM768. Der Client vertraut nur dem Zertifikat aus der Einladung.
- Zugang braucht den 32-Byte-Schlüssel der Einladung. Jedes Gerät weist sich mit einem Ed25519-Schlüssel aus, dessen Signatur an die jeweilige TLS-Verbindung gebunden ist.
- Rechte prüft allein der Server. Niemand kann Personen mit gleicher oder höherer Rolle verwalten.
- Quelladressen werden vor dem Handshake bestätigt. Offene Handshakes, Nachrichten, Sprache und Bilder sind pro Verbindung begrenzt, und jede Identität ist nur einmal verbunden: Das neueste Fenster ersetzt das ältere.
- Namen mit unsichtbaren oder die Schreibrichtung ändernden Zeichen werden abgelehnt. Im Chat steht die vom Server vergebene Nutzer-ID neben dem Namen.
- Dateien erreichen nur die Personen, die auch die Nachricht sehen. Sie werden nach einem Tag und bei jedem Neustart gelöscht.
- Vorschauen und GIFs holt der Server. Fremde Seiten sehen daher nie die Adresse eines Mitglieds, und der Server ruft nur öffentliche IPv4-Adressen auf, nie das eigene Netz.
- Von Einladungslinks speichert der Server nur eine Prüfsumme. Browser weisen sich wie Geräte mit einem Ed25519-Schlüssel aus, den die Seite nicht auslesen kann.
- Was Moderatoren und Admins tun, steht 90 Tage im Protokoll.
- Eine Bildschirmfreigabe beginnt nur nach eigenem Klick und Zuschauen nur nach eigener Zustimmung.

**Was nicht geschützt ist**

- **Die Mitschrift** hört unverschlüsselt mit. Wer ihr zustimmt, gibt dem Server für diese Zeit den Schlüssel der eigenen Stimme. Alle anderen Stimmen, Chat und Bilder bleiben zu.
- **Browser** bekommen ihr Programm vom Server. Wer ihn betreibt, könnte eine veränderte Seite ausliefern. Deshalb steht „Browser“ neben diesen Namen. Für Vertrauliches ist die App besser.
- **Der Server sieht weiterhin**, wer wann mit wem in welchem Raum ist, Namen, Rollen, Größe und Zeitpunkt von Nachrichten, wem eine Direktnachricht gilt, sowie Würfe, GIF-Suchen, Effekte und Links, für die du die Vorschau eingeschaltet hast.
- Ohne verglichene Sicherheitsnummer vertraust du dem Server, dass er beim ersten Treffen die richtigen Schlüssel weitergibt.
- Gebaut ist das auf geprüften Bausteinen (OpenMLS, libcrux). Wyrmchime selbst hat noch niemand Unabhängiges geprüft.
- Nachrichten von vor Version 0.6 liegen unverschlüsselt auf dem Server, bis sie ablaufen. Sie tragen ein Auge.
- Der Web-Client ist nur so vertraulich wie das HTTPS des Proxys davor. Der hybride Schlüsselaustausch gilt nur für die App.
- Tägliche Sicherungen liegen neben den Originalen. Nachrichten darin sind verschlüsselt, Namen, Rollen und der Serverschlüssel nicht.
- Dateien werden nicht auf Schadsoftware geprüft.
- Der verschlüsselte Verlauf eines Raums bleibt auf dem Server, bis er abläuft oder der Raum gelöscht wird. Lesen kann ihn nur, wer damals dabei war, und nur auf demselben Gerät.
- Die Mitschrift bleibt im Arbeitsspeicher des Servers, aber alle im Raum können sie bei sich speichern.
- Anzeigenamen sind frei wählbar. Im Zweifel zählt die Nutzer-ID.
- Eine Sperre gilt für die Geräteidentität. Wer die Einladung noch hat, kann mit einem neuen Schlüssel als Gast wiederkommen. Für einen harten Schnitt den Server mit neuem Dateinamen starten und neu einladen. Rollen und Räume beginnen dann von vorn.
- Ein Gerät benutzt auf allen Servern denselben Schlüssel und ist dort wiedererkennbar.
- Unter Windows bestimmen die Rechte des Ordners, wer Einladung und Schlüssel lesen darf.

## Prüfen

```bash
./build.sh test
./build.sh clippy --all-targets
cargo audit
```

Die Tests starten einen echten Server auf Loopback und prüfen unter anderem Rollen, Raumtrennung, Direktnachrichten, Freigaben, Sperren und einen vollen Raum. Die folgenden drei Tests benötigen eine passende Umgebung. Der letzte braucht Schreibrechte auf `/dev/uinput`. Weitere Sondertests stehen im [Abnahmebericht](docs/ABNAHME.md).

```bash
xvfb-run -a env -u WAYLAND_DISPLAY ./build.sh test --lib virtual_display -- --ignored
SDL_AUDIODRIVER=disk ./build.sh test --test devices -- --ignored
./build.sh test --lib sees_a_key -- --ignored
```

## Aufbau

| Pfad | Aufgabe |
| --- | --- |
| `src/server.rs` | Räume, Rollen und Verteilung |
| `src/net/` | QUIC-Transport, Anmeldung, Identitäten und Datenbank |
| `src/audio/` | Geräte, Opus, Jitterpuffer und Echofilter (AEC3) |
| `src/video/` | Kamera, H.264, Hintergründe und Videoplayer |
| `src/gate/` | Web-Client: Seite, WebSocket, Dateien |
| `src/dice.rs` | Würfelformeln |
| `src/audio/deck.rs` | Klänge und Musik |
| `src/backup.rs` | Sicherung und Wiederherstellung |
| `src/update.rs` | Updates suchen, prüfen und einspielen |
| `src/keys.rs` | Taste für Push-to-Talk, auch außerhalb des Fensters |
| `src/screen.rs` | Bildschirmaufnahme mit angepasster Bildrate |
| `src/transcript.rs` | Mitschrift auf dem Server |
| `src/web.rs` | Linkvorschau und GIPHY |
| `src/desktop/` | Fenster, Bedienelemente und Sitzung |
| `src/desktop/theme.rs` | Designs: Farben, Knöpfe, Rahmen und Mauszeiger |

Die Oberfläche passt sich an: Unter 860 px Breite wechselt sie in ein einspaltiges Layout, ab 360 px ist sie nutzbar.

Automatische Wiederverbindung ist in der Desktop-App und im Web-Client vorhanden. Native Apps für iOS und Android sowie Hardware-Kodierung unter Linux stehen noch aus. Die Pakete für Windows und macOS haben noch kein Herausgeber-Zertifikat, das System kann beim ersten Start deshalb warnen.

## Fremde Bestandteile

- Schriften und Symbole: [Inter](assets/Inter-LICENSE.txt), [Alegreya Sans](assets/AlegreyaSans-LICENSE.txt), [IBM Plex Mono](assets/PlexMono-LICENSE.txt), [Spectral](assets/Spectral-LICENSE.txt), [Noto Color Emoji](assets/NotoColorEmoji-LICENSE.txt) (OFL 1.1) und [Lucide](assets/Lucide-LICENSE.txt).
- Freistellen der Person: [Robust Video Matting](https://github.com/PeterL1n/RobustVideoMatting) (`assets/person.onnx`, GPL-3.0).
- Mitschrift: Phonon 2.5 von Fermion Research auf Grundlage von NVIDIA Parakeet TDT 0.6B v3 (CC-BY-4.0). Das Modell wird geladen, nicht mitgeliefert.
- GIFs: Powered by GIPHY. Es gelten die Bedingungen von GIPHY für den eigenen Schlüssel.
- Im Bild oben: *Big Buck Bunny*, © Blender Foundation, CC-BY 3.0.

## Lizenz

Copyright © 2026 Patrick Weppelmann.

Wyrmchime ist freie Software unter der **GNU General Public License, Version 3** ([LICENSE](LICENSE)). Wer eine veränderte Fassung weitergibt, muss deren Quelltext unter derselben Lizenz offenlegen. Das Programm kommt ohne jede Gewährleistung.
