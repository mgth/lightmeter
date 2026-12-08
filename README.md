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

- **ArgyllCMS**, avec `spotread` dans le `PATH` (ou désigné par la variable
  `LIGHTMETER_SPOTREAD`) et les règles udev qui donnent accès à la sonde.
  Testé avec Argyll 3.5.0.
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

## Fonctionnement

LightMeter garde ouverte une seule session
`spotread -c <port> -N -a -s -H -Q 1931_2` derrière un pseudo-terminal et lit
sa sortie ligne à ligne. Quelques particularités de `spotread` :

- Argyll 3.5 refuse de tourner avec `ARGYLL_NOT_INTERACTIVE` : d'où le passage
  par `script(1)`.
- Sans sonde USB, `spotread` attend indéfiniment un instrument série sur
  `/dev/ttyS0`. Le port est donc choisi d'après la liste de `spotread -?`.
- En mode ambiant, `-T` **masque** la CCT, l'IRC, le TLCI et TM-30, qui
  s'affichent par défaut.
- Au menu, un premier `q` ne fait qu'interrompre : il en faut deux pour
  quitter.

Les réponses automatiques aux demandes de calibration et aux messages de
molette mal placée reprennent le code de LittleBigMouse ; elles n'ont pas
encore été éprouvées sur la ColorMunki, que `-N` dispense de calibration au
démarrage. Le chemin Windows existe dans le code mais n'a jamais été testé.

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
bout en bout pilote la vraie session :

```bash
cargo test -- --ignored --nocapture live_probe
```

## Licence

GPL-3.0-or-later : voir [LICENSE](LICENSE).
