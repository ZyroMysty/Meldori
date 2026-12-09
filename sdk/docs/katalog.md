# Plugin-Katalog (Meldori Hub)

Der Katalog ist eine Sammlung geprüfter Plugins, die Meldori unter **Plugins → Entdecken** anzeigt.
Technisch ist er nur ein Ort mit drei Dingen:

```
index.json        Liste aller Plugins, Versionen, Prüfsummen und Sperren
index.json.sig    Signatur des Index mit dem Katalog-Schlüssel
packages/         die gegengezeichneten .meldpack-Dateien
```

Dieser Ort kann ein **Ordner** sein (zum Testen, oder z. B. auf einem Netzlaufwerk) oder eine
**Web-Adresse**, unter der dieselben Dateien liegen (später z. B. GitHub Pages). Die App braucht
keinen eigenen Server.

## Vertrauen

1. Der Entwickler signiert sein Paket (`meldori-plugin pack --sign`).
2. Die Katalog-Betreiberin prüft es und zeichnet es mit dem **Katalog-Schlüssel** gegen. Die
   Gegenzeichnung gilt für den Inhalt **und** für den Schlüssel des Entwicklers. Sie lässt sich also
   nicht auf ein anderes Paket übertragen.
3. Der öffentliche Katalog-Schlüssel ist in die App eingebaut
   (`crates/editor-catalog/catalog-keys.txt`). Der private Schlüssel liegt nur bei der Betreiberin
   in `%USERPROFILE%\.meldori\catalog-key.json`, nie im Repository.

Meldori installiert aus dem Katalog nur, wenn alles stimmt:
- Die Signatur des Index ist gültig.
- Größe und SHA-256 des heruntergeladenen Pakets passen zum Index.
- Das Paket ist gegengezeichnet.
- ID und Version stimmen mit dem Index überein.

Solche Plugins sind in der App als **geprüft** markiert.

Gehört eine Plugin-ID einmal einem Entwickler-Schlüssel, kann ein anderer Schlüssel keine neue
Version dieser ID einreichen.

## Pflege mit `meldori-catalog`

```
cargo build --release -p meldori-catalog
```

| Befehl | Was er tut |
|---|---|
| `keygen` | Katalog-Schlüssel erzeugen (nur einmal; **sichern!**) |
| `pubkey` | öffentlichen Schlüssel ausgeben, z. B. für `catalog-keys.txt` |
| `init <katalog>` | leeren Katalog anlegen |
| `add <katalog> <paket.meldpack>` | prüfen (wie die App), gegenzeichnen, aufnehmen, Index neu signieren |
| `revoke <katalog> <id> [version …] --reason TEXT` | Plugin oder einzelne Versionen sperren |
| `list <katalog>` | Signatur prüfen und Inhalt anzeigen |

Ein neues Plugin aufnehmen:

```
meldori-catalog add C:\Meldori-Hub eingereicht\dev.name.effekt-1.0.0.meldpack
```

## Was die App macht

- **Laden:** beim Start und danach alle 24 Stunden. Den letzten gültigen Index speichert sie
  zwischen, damit die Sperrliste auch **ohne Internet** gilt.
- **Sperren:** Gesperrte Plugins (alle Versionen mit `"*"` oder einzelne) werden sofort
  abgeschaltet, und die Nutzerin bekommt einen Hinweis. Gesperrte Versionen bietet die App nicht an.
- **Updates:** Gibt es eine neuere Version, erscheint ein Punkt am Plugins-Knopf. In der Übersicht
  steht dann ein Knopf „Aktualisieren“. Optional aktualisiert die App automatisch.
- **Fehlende Plugins:** Nutzt ein Projekt ein Plugin, das fehlt, aber im Katalog steht, zeigt der
  Inspektor „Aus dem Katalog installieren“.

## Zum Testen

Debug-Builds vertrauen zusätzlich einem Testschlüssel aus der Umgebungsvariablen
`MELDORI_TEST_CATALOG_KEY` (öffentlicher Schlüssel, hex). Release-Builds ignorieren sie.

```
meldori-catalog keygen --key test-key.json
meldori-catalog init test-hub --key test-key.json
meldori-catalog add test-hub plugin.meldpack --key test-key.json
```

Dann die App mit `MELDORI_TEST_CATALOG_KEY=<pubkey>` starten und unter **Plugins → Entdecken** den
Ordner `test-hub` als Katalog wählen.

## Später: Einreichen über GitHub

Geplant (PLAN.md Abschnitt 7.1, **noch nicht eingerichtet**): Entwickler reichen ihr Paket per
Pull Request ein. Eine Action prüft es mit `meldori-catalog add` in einem Probelauf. Nach dem Merge
zeichnet sie es gegen und veröffentlicht `index.json`. Die App-Seite bleibt dabei unverändert.
