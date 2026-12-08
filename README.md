# LightMeter

Spectromètre de lumière ambiante : LightMeter pilote une sonde de
calibration supportée par [ArgyllCMS](https://www.argyllcms.com/) en mode
ambiant et affiche le spectre de la lumière mesurée, avec son éclairement et
ses indices de qualité.

Portage Rust/egui d'une application WPF écrite en 2016.

![LightMeter, trois mesures simulées](docs/capture.png)

## Ce qui est mesuré

Pour chaque mesure, LightMeter montre :

- le **spectre** en mW/(m²·nm), de 380 à 730 nm (106 points en haute
  résolution, 36 sinon) ;
- l'**éclairement** en lux et l'indice de lumination (IL) suggéré à ISO 100 ;
- la **température de couleur** (CCT), le Duv et les températures planckienne
  et lumière du jour les plus proches ;
- l'**indice de rendu des couleurs** Ra, R9 et les indices R1 à R14 ;
- le **TLCI** et les indices **IES TM-30-15** Rf et Rg ;
- la chromaticité x, y et la couleur apparente de la lumière.

Le graphe superpose les mesures, remplit celle qui est sélectionnée avec les
couleurs du spectre et lit les valeurs sous le curseur. Chaque longueur d'onde
y garde la teinte perçue de la raie correspondante (table CIE 1931 2°,
teinte OKLab, couleur sRGB la plus saturée de cette teinte), et sa clarté suit
sa part réelle de la luminance, ȳ(λ) × puissance : une raie bleue intense
reste sombre, comme à l'œil. La bande sous l'axe montre un spectre d'énergie
égale. Les spectres peuvent
être affichés en valeurs absolues, divisés par l'éclairement ou ramenés à un
pic de 1, et soustraits l'un de l'autre (A − B).

## Prérequis

- **ArgyllCMS**, testé avec la version 3.5.0. `spotread` est cherché dans le
  `PATH`, puis dans le dossier Argyll configuré dans DisplayCAL
  (`argyll.dir`), puis sous Windows dans les dossiers `Argyll*` habituels
  (`Program Files`, racine du disque, téléchargements de DisplayCAL). La
  variable `LIGHTMETER_SPOTREAD` impose un chemin. Sous Linux, il faut les
  règles udev d'Argyll ; sous Windows, son pilote USB (voir plus bas).
- **Une sonde spectrale** avec mode ambiant : un colorimètre ne donne pas de
  spectre. Testé avec une **X-Rite ColorMunki Photo**, molette sur la
  position ambiant (diffuseur).
- Linux : `script` (util-linux), qui fournit le pseudo-terminal dont
  `spotread` a besoin.

Sans `spotread`, ou avec `--simulation`, l'appli démarre en **mode
simulation** : elle génère des spectres d'halogène, de lumière du jour, de LED
et de tube fluorescent, utiles pour essayer l'interface sans sonde.

## Utilisation

```bash
cargo run --release
```

Cliquer sur **Mesurer** ou appuyer sur Espace. Les mesures s'enregistrent au
format JSON (`.lightmeter`) et s'exportent en CSV, une colonne par mesure. Un
fichier `.lightmeter` passé en argument est ouvert au démarrage.

## Installation sous Linux

```bash
cargo install --path .
install -Dm644 assets/lightmeter.svg ~/.local/share/icons/hicolor/scalable/apps/lightmeter.svg
install -Dm644 assets/lightmeter.desktop ~/.local/share/applications/lightmeter.desktop
```

L'appli apparaît alors dans le menu. L'entrée lance `lightmeter` par le PATH de
la session graphique, qui n'inclut pas toujours `~/.cargo/bin` ; dans ce cas,
un lien suffit : `ln -s ~/.cargo/bin/lightmeter ~/.local/bin/lightmeter`. Sous Wayland, l'icône de la fenêtre vient
de ce fichier `.desktop`, associé par l'identifiant d'application `lightmeter` ;
sous X11 et Windows, elle est intégrée au programme.

## Windows

Pas encore essayé sur une vraie machine Windows : le programme se compile,
son installeur a été éprouvé sous Wine, et la voie qu'il emprunte pour piloter
`spotread` (pipes et `ARGYLL_NOT_INTERACTIVE`) a été validée avec la sonde,
mais sous Linux.

### Installeur

L'installeur MSI se construit depuis Linux, avec la cible Rust
`x86_64-pc-windows-gnu`, MinGW-w64 et msitools (`wixl`) :

```bash
packaging/windows/build-msi.sh
```

Il produit `target/wix/lightmeter-<version>-x86_64.msi`, qui installe
LightMeter dans `Program Files`, ajoute un raccourci au menu Démarrer,
associe les fichiers `.lightmeter` et s'enregistre dans « Ajout/suppression
de programmes » ; une nouvelle version remplace l'ancienne. La source,
`packaging/windows/lightmeter.wxs`, suit la syntaxe WiX 3 et se construit
aussi avec WiX sous Windows. L'installation demande les droits
d'administrateur.

La CI GitHub (`.github/workflows/ci.yml`) lance les tests, construit le MSI
de la même façon sous Ubuntu, puis l'installe et le désinstalle sur un
Windows, en vérifiant fichiers, raccourci, association et entrée de
désinstallation. Le MSI et sa somme SHA-512 sont gardés en artefact ; un tag
`v*` les joint à la release GitHub.

L'exécutable seul se construit avec `cargo build --release` sous Windows, ou
`cargo build --release --target x86_64-pc-windows-gnu` depuis Linux. Il ne
dépend que de DLL système (UCRT, présente depuis Windows 10) et embarque son
icône ; en release, il n'ouvre pas de console, et `spotread` tourne sans
fenêtre.

### ArgyllCMS

L'installeur n'inclut pas ArgyllCMS : il faut l'installer à part, par
exemple dans `C:\Program Files\Argyll_V3.5.0`, où LightMeter le trouve, ou via
DisplayCAL. Argyll a aussi besoin de son propre pilote USB (libusb-win32)
pour les sondes X-Rite comme la ColorMunki : voir « Installing the software
on Microsoft Windows » dans la documentation d'ArgyllCMS.

## Fonctionnement

LightMeter garde ouverte une seule session
`spotread -c <port> -N -a -s -H -Q 1931_2` et lit sa sortie ligne à ligne :

- sous Unix, derrière un pseudo-terminal fourni par `script(1)`, avec des
  touches brutes ;
- sous Windows, par des pipes avec `ARGYLL_NOT_INTERACTIVE=1` : chaque touche
  est alors un caractère suivi d'un retour, écrits ensemble, et les invites
  arrivent sans fin de ligne. LightMeter répond donc aux invites de
  calibration dès qu'elles apparaissent, sans attendre la fin de la ligne.

Quelques particularités de `spotread` :

- Sans sonde USB, `spotread` attend indéfiniment un instrument série sur
  `/dev/ttyS0` (ou `COM1`). Le port est donc choisi d'après la liste de
  `spotread -?`, sans les ports série.
- En mode ambiant, `-T` **masque** la CCT, l'IRC, le TLCI et TM-30, qui
  s'affichent par défaut.
- Au menu, un premier `q` ne fait qu'interrompre : il en faut deux pour
  quitter.

Les réponses automatiques aux demandes de calibration et aux messages de
molette mal placée reprennent le code de LittleBigMouse ; elles n'ont pas
encore été éprouvées sur la ColorMunki, que `-N` dispense de calibration au
démarrage.

## Capture d'écran

L'option `screenshot` enregistre la fenêtre au troisième rendu puis quitte ;
`LIGHTMETER_DEMO=n` crée n mesures simulées au démarrage :

```bash
LIGHTMETER_SCREENSHOT=capture.png LIGHTMETER_DEMO=3 cargo run --features screenshot
```

## Tests

```bash
cargo test
```

Le décodage est testé sur une sortie réelle de ColorMunki Photo
(`testdata/colormunki-photo-ambient.log`). Avec la sonde branchée, un test de
bout en bout pilote la vraie session, en pseudo-terminal (`live_probe`) et
par pipes comme sous Windows (`live_probe_pipe`) :

```bash
cargo test -- --ignored --test-threads 1 --nocapture live_probe
```

## Licence

GPL-3.0-or-later : voir [LICENSE](LICENSE).
