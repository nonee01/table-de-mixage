# Table de mixage

![La table de mixage, ses cinq voies, ses filtres et le téléphone qui sert de micro](media/plate.webp)

Une table de mixage pour le TP de traitement du signal : cinq voies (deux micros, une musique, une voix de synthèse, un bruit de test), et sur chaque voie les blocs vus en cours, que l'on coche pendant qu'on parle :

- **Numérisation** (chap. 3) : la voie repasse dans un convertisseur plus lent et moins fin. Filtre anti-repliement, f_e de 48 à 2 kHz, quantification sur 1 à 16 bits par arrondi ou troncature, restitution par un passe-bas à f_e/2. La table mesure le RSB et le met à côté de 6 n + 1,76 dB.
- **Limiteur** : un cri sort au niveau de la parole.
- **Coupe-cri** : un cri ne sort plus du tout, la parole passe toujours.
- **Anti-bruit** : soustraction spectrale, un ventilateur ou un ronflement de 50 Hz disparaît.
- **Égaliseur** à trois bandes (filtres RIF du cours).
- **Filtre** : passe-bas, passe-haut, passe-bande ou coupe-bande, réglé dans l'onglet Filtres (f_c, f_bas, f_haut, t_0, Hamming, valeurs de la simulation du TP) : on enlève une bande de fréquences, ou on n'écoute qu'elle. En RIF comme au TP, ou en RII de Butterworth d'ordre 2 par la transformation bilinéaire (chap. 5), avec H(z), l'équation aux différences et les pôles dans le plan z.

Le tracé montre en direct le signal avant et après les blocs, en temps (Signal) ou en fréquence (Spectre, en dB). Le bouton **Enregistrer** écrit la voie choisie avant et après ses blocs dans deux fichiers WAV.

Un téléphone Android sert de micro par le Wi-Fi avec l'appli « Micro table » (dossier `telephone/`) : elle affiche une adresse et un code à six chiffres à taper dans la table.

L'onglet **Filtres** règle le filtre de chaque voie, et en vue Spectre le tracé montre en tirets |H(f)| théorique de l'égaliseur et du filtre de la voie choisie, comme dans la simulation du TP.

## En ligne de commande

`mixage` fait en ligne de commande tout ce que fait une voie de la table : il passe un fichier dans la voie entière ou dans le seul Filtre, fabrique les sons de test de la voie Bruit, donne un spectre, et lance les tâches du dépôt. Dans `son voie`, un bloc s'allume avec son nom ou dès qu'on donne une de ses options, et les blocs vont dans l'ordre de la table.

```
mixage                                  # ouvre la table, comme mixage lancer
mixage son voie voix.wav telephone.wav --fe 8000 --bits 8
mixage son voie balayage.wav replie.wav --fe 8000 --sans-anti-repliement
mixage son voie cri.wav sans-cri.wav --anti-bruit --apprendre --coupe-cri --seuil-cri -20
mixage son voie musique.mp3 radio.wav --graves -6 --rii --type passe-bande --f-bas 300 --f-haut 3400
mixage son filtre musique.mp3 sans-voix.wav --type coupe-bande --f-bas 300 --f-haut 3400
mixage son filtre voix.wav sans-50-hz.wav --prereglage rii-coupe-50-hz
mixage son generer balayage.wav --type balayage --duree 10
mixage son spectre sans-voix.wav --pics 10
mixage projet lancer | test | windows | telephone
mixage help son voie
```

`cargo build --release -p table-de-mixage` le construit avec la table, `./target/release/mixage installer` le copie dans `~/.local/bin` avec la table et ses pages de man (`man mixage`, `man mixage-son-filtre`).

## Télécharger (Windows)

Dans [Releases](https://github.com/nonee01/table-de-mixage/releases), le zip « Table-de-mixage-windows » : on le décompresse (sur une clé USB si on veut), puis on double-clique sur « Lancer la table de mixage.bat ». Rien à installer. `LISEZMOI.txt` dans le dossier explique la démonstration pas à pas.

## Construire

- Linux : `cargo run --release -p table-de-mixage`
- Windows, sans rien d'installé : double-cliquer sur `construire.bat`. Il installe les outils C++ de Microsoft et Rust s'ils manquent (environ 5 Go et 30 à 45 minutes la première fois), construit, ajoute la voix de synthèse dans `dist\Table de mixage\`, puis lance la table. Si Smart App Control est actif, il propose de le désactiver (une question, puis l'autorisation administrateur de Windows), car celui-ci bloquerait aussi un programme construit sur place.
- Windows, depuis Linux : `bash packaging/windows.sh` (cargo-xwin) ; sous Windows ou dans GitHub Actions, le même script construit en natif.
- L'appli téléphone : `telephone/construire.sh` (NDK Android, Rust, Gradle).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

Only `table-de-mixage.exe`, built from this repository's source by the GitHub Actions workflow `.github/workflows/windows.yml`, is signed. The bundled Piper text-to-speech engine (`piper/`, MIT, with espeak-ng under GPL-3.0) and the French voice are upstream open-source components shipped unsigned.

- Committers and reviewers: [nonee01](https://github.com/nonee01)
- Approvers: [nonee01](https://github.com/nonee01)

## Privacy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

The only network use is the phone microphone: when the user types a phone's address and code, the PC connects to that phone on the local network and receives its microphone sound. Nothing leaves the local network.

## Licence

MIT, voir [LICENSE](LICENSE). Police [TeX Gyre Heros](https://www.gust.org.pl/projects/e-foundry/tex-gyre/heros) (GUST Font License, voir `app/assets/LISEZMOI-polices.txt`), logo de l'ENSAM Meknès. Composants inclus dans le zip Windows : [Piper](https://github.com/rhasspy/piper) (MIT), espeak-ng (GPL-3.0), voix [fr_FR-siwis-medium](https://huggingface.co/rhasspy/piper-voices). Le « Test cri » (`app/assets/test-cri.flac`) : une phrase dite par cette voix, puis le cri « ahhh » de UncleSigmund sur Freesound, domaine public (CC0), [via Wikimedia Commons](https://commons.wikimedia.org/wiki/File:UncleSigmund_-_ahhh_(cc0)_(freesound).mp3).
