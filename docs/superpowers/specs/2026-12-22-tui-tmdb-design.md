# ani-dl 2 : interface plein écran, TMDB et téléchargements

Statut : à valider. « (choix de Claude) » marque une décision prise par Claude, pas demandée telle quelle.

## Intention

Remplacer la suite de menus actuelle par une application de terminal agréable et fluide : parcourir, choisir et lancer un anime sans quitter le terminal, avec de vraies fiches (affiche, synopsis, note) et un suivi des téléchargements.

## Demandé par l'utilisateur

- Informations sur les animes via TMDB.
- Une TUI plus belle et plus fluide pour naviguer.
- Une meilleure ergonomie générale en CLI/TUI.
- Un menu avec l'historique des téléchargements, en cours et terminés.
- L'affichage des images dans le terminal.

Il a aussi approuvé les propositions suivantes : lecture des vidéos locales, rubrique « Où regarder », commandes directes, livraison en trois étapes.

## Hors périmètre

- **Contourner Cloudflare ou tout autre blocage.** `episodes.js` renvoie un 403 sur le site actuel : l'app affiche l'erreur et s'arrête là. Pas d'imitation de navigateur, de cookies importés ni de proxy.
- Ajouter une nouvelle source de vidéos. Le trait `Source` reste le point d'extension.
- Comptes TMDB, notes ou listes en ligne ; scans et mangas ; lecteur vidéo intégré.

## Ce qui ferait échouer le projet

- L'écran se fige pendant une requête ou un téléchargement.
- Une vidéo est supprimée sans confirmation explicite.
- L'app est inutilisable sans clé TMDB, sans réseau ou sans images.
- Le terminal reste cassé après une erreur ou un `Ctrl-C`.

## Contraintes

- Rust 2024, macOS, Linux et Windows. Interface en français.
- Outils externes : `mpv` et `yt-dlp`. Ils peuvent être absents, ou présents mais incapables de démarrer (constaté sur la machine de l'utilisateur : `mpv` 0.41 ne trouve plus `libavcodec.62`).
- TMDB : gratuit pour un usage non commercial. L'écran « À propos » affiche « This product uses the TMDB API but is not endorsed or certified by TMDB. », le logo TMDB (en image si le terminal le permet, sinon le nom « TMDB ») et un lien vers https://www.themoviedb.org. En cas de réponse 429, attendre avant de réessayer.
- « Où regarder » : la mention « Source : JustWatch » apparaît à côté des données.

## Approches envisagées

1. **`ratatui`, une vraie application plein écran (retenue).** Contrôle total de l'affichage, images via `ratatui-image`, tâches de fond possibles. Contrepartie : l'interface de `main.rs` est réécrite.
2. **Améliorer les menus `inquire`.** Peu de travail, mais chaque menu bloque le programme : ni onglets, ni affiche à côté d'une liste, ni téléchargements en arrière-plan.
3. **Une interface web locale.** Images et mise en page faciles, mais on quitte le terminal, ce qui contredit la demande.

L'utilisateur a validé l'approche 1.

## L'interface

Quatre onglets : **Accueil │ Recherche │ Bibliothèque │ Téléchargements (n)**. `n` est le nombre de téléchargements actifs ou en attente, visible partout. La ligne du bas montre les touches utiles à l'écran courant.

```
┌ ani-dl ── Accueil │ Recherche │ Bibliothèque │ Téléchargements (2) ┐
│ / frier_                                                           │
├──────────────────────┬─────────────────────────────────────────────┤
│ ▸ Frieren            │ [affiche]  Frieren                   ★ 8.8  │
│   Fruits Basket      │            2023 · Aventure, Drame           │
│   Fire Force         │ Synopsis en français…                       │
│                      │ Où regarder : Crunchyroll, ADN (JustWatch)  │
│                      │ S1  ✓1 ✓2 ▶3 ·4 ·5                          │
├──────────────────────┴─────────────────────────────────────────────┤
│ ↑↓ choisir  ⏎ ouvrir  / chercher  Tab onglet  ? aide  q quitter    │
└────────────────────────────────────────────────────────────────────┘
```

Règles communes :

- **Touches :** flèches ou `hjkl`, `Entrée` ouvre, `Échap` revient, `Tab`/`Maj-Tab` et `1`–`4` changent d'onglet, `/` cherche, `?` ouvre l'aide (qui contient « À propos » et les mentions TMDB et JustWatch), `q` quitte. Dans un champ de texte, les lettres s'écrivent.
- **Souris :** clic pour choisir, molette pour défiler.
- **Chargement :** chaque zone montre son propre indicateur ; le reste répond toujours. Une réponse arrivée après un changement de sélection est ignorée.
- **Erreurs :** affichées dans la zone concernée avec la cause et la touche pour réessayer. Elles ne disparaissent pas seules.
- **Petit terminal :** sous 80 colonnes, la liste et la fiche s'affichent l'une après l'autre. Sous 40×12, un message demande d'agrandir. (choix de Claude)
- **Hors ligne :** l'interface s'ouvre tout de suite. Le miroir est cherché en arrière-plan, au premier besoin ; son échec ne touche que la recherche sur la source. Aujourd'hui l'app quitte si aucun miroir ne répond.
- **Couleurs :** `NO_COLOR` est respecté et aucune information ne dépend de la couleur seule.

### Accueil

« Reprendre » (épisodes commencés, le plus récent d'abord), « Derniers ajouts » à la bibliothèque, puis « Tendances » (séries d'animation japonaise du moment sur TMDB). Sans clé TMDB, « Tendances » est remplacé par une invitation à en ajouter une.

### Recherche

La recherche part 300 ms après la dernière frappe et interroge TMDB et la source en parallèle. Les résultats de même titre (casse, accents et ponctuation ignorés) sont fusionnés ; les autres restent des lignes séparées. En cas de doute, ne pas fusionner. Chaque ligne indique son origine.

Parcourir la liste n'affiche que les informations TMDB. Saisons et épisodes ne sont demandés à la source qu'à l'ouverture de la fiche (`Entrée`), puis gardés en mémoire jusqu'à la fermeture, pour limiter les requêtes. (choix de Claude)

Ouvrir une série venue de TMDB (y compris des « Tendances ») la cherche sur la source avec ses titres français, original et alternatifs. Un titre identique est associé d'office ; sinon l'app propose les résultats proches à choisir, ou une fiche d'information seule. (choix de Claude)

### Fiche

Affiche, titre, année, genres, note, synopsis en français (à défaut en anglais), « Où regarder » pour le pays configuré (`FR` par défaut), puis saisons et épisodes.

Les saisons affichées sont celles de la source ou de la bibliothèque, jamais celles de TMDB, car les découpages diffèrent (les « sagas » de One Piece). Les libellés de la source sont conservés (« Films », « Saga 1 »), alors que l'app actuelle les remplace par un numéro.

`m` corrige l'association entre la source et TMDB, dans les deux sens ; ce choix est mémorisé.

**Épisodes.** (choix de Claude)

| Touche | Effet |
|---|---|
| `Entrée` | lit le fichier local s'il existe, sinon lit en streaming |
| `t` | télécharge l'épisode, ou la sélection |
| `Espace` / `a` | sélectionne un épisode / toute la saison |
| `l` | change de langue |
| `b` | ouvre la page de la vidéo dans le navigateur (hébergeur non pris en charge) |

Le navigateur ne s'ouvre plus tout seul après un échec : l'app le propose. La position n'est pas suivie dans ce cas.

**Langue.** Une préférence générale (`vostfr` par défaut), puis le dernier choix fait pour chaque anime. Si la langue voulue manque, l'app en propose une autre au lieu de changer en silence. Si la vérification des langues est bloquée, elle affiche « autres langues : vérification impossible ». (choix de Claude)

**Source bloquée.** Si la liste des épisodes est refusée (le 403 actuel), la fiche affiche la cause à la place des épisodes distants ; les épisodes locaux restent lisibles.

### Bibliothèque

Parcourt les dossiers configurés et reconnaît la structure déjà produite par l'app : `Nom/S1/Nom S1E02.ext`. Les nouveaux téléchargements la suivent, avec trois précisions (choix de Claude) :

- `S1` vient du numéro donné par la source (`saison1`), plus de la position sur la page, qui change si une saison est ajoutée. Les autres groupes prennent leur libellé : `Nom/Films/Nom Films E01.ext`.
- La langue est ajoutée sauf en VOSTFR : `Nom S1E02 VF.ext`. VF et VOSTFR ne s'écrasent donc plus.
- Les caractères interdits (`/`, `:`…) sont remplacés.

La fiche d'un anime de la bibliothèque montre les épisodes locaux et propose de chercher les autres sur la source.

Les autres vidéos sont listées dans « Non classés », sous leur nom de fichier, et restent lisibles. Formats : mkv, mp4, webm, avi, mov.

États d'un épisode : `·` non vu, `▶` commencé, `✓` vu. Vu = 90 % de la durée atteints. `v` bascule vu/non vu. `D` supprime le fichier après une confirmation qui affiche son nom ; il va à la corbeille du système, et si c'est impossible l'app le dit et ne supprime rien.

### Téléchargements

```
│ EN COURS                                                           │
│ ▸ Frieren S1E04    ■■■■■■■■■■□□□□□□  62%   4,1 Mo/s   1 min 20     │
│ EN ATTENTE                                                         │
│   Frieren S1E06                                                    │
│ HISTORIQUE                                                         │
│   ✓ Frieren S1E03      aujourd'hui 14:02    312 Mo                 │
│   ✗ Fire Force S1E01   hier 21:40           vidéo introuvable      │
│ ⏎ lire   r réessayer   x annuler   o ouvrir le dossier   d retirer │
```

- 3 téléchargements simultanés, réglable de 1 à 6.
- L'historique est conservé entre deux lancements, avec date, taille ou cause d'échec (dernière erreur utile de `yt-dlp`, aujourd'hui masquée).
- `x` arrête et conserve le fichier partiel ; `r` reprend si la source le permet.
- `d` retire une ligne de l'historique, jamais la vidéo.
- Quitter avec un téléchargement actif demande confirmation. Les éléments interrompus reviennent « en attente » au prochain lancement et ne repartent qu'avec l'accord de l'utilisateur. (choix de Claude)
- Un hébergeur de vidéo qui refuse `yt-dlp` produit une ligne en échec avec la cause, sans nouvel essai automatique.

### Images

`ratatui-image` choisit kitty, iTerm2, Sixel ou des blocs de couleur. Affiches chargées en arrière-plan et gardées en cache (200 Mo au plus, les plus anciennes supprimées d'abord ; choix de Claude). Réglage `images = auto | blocs | non`.

## Lecture

L'app cède le terminal à `mpv` si nécessaire et le récupère proprement à la fin. Elle enregistre la position au moins toutes les 10 secondes et à la fermeture, puis reprend 5 secondes avant. Le mécanisme (IPC, script Lua ou autre) est laissé au constructeur, à condition de marcher sur les trois systèmes. Si `mpv` ne démarre pas, l'erreur est affichée avec le renvoi vers `ani-dl doctor`.

## Commandes

| Commande | Effet |
|---|---|
| `ani-dl` | ouvre l'Accueil |
| `ani-dl frieren` | ouvre la Recherche avec ce texte |
| `ani-dl continue` | relance le dernier épisode commencé |
| `ani-dl doctor` | vérifie `mpv`, `yt-dlp`, la clé TMDB, les miroirs, le support des images |
| `ani-dl --help`, `--version` | usage habituel |

`doctor` lance réellement les outils, affiche une ligne par vérification avec le remède, et sort en erreur si `mpv` ou `yt-dlp` est inutilisable. `ani-dl -- continue` cherche le mot « continue ». Si la sortie n'est pas un terminal, `ani-dl` seul affiche l'aide.

## Réglages et données

- `~/.config/ani-dl/config.toml` : dossiers de la bibliothèque, dossier de téléchargement, langue préférée, pays, images, téléchargements simultanés. `mirrors.txt` et les variables `ANIME_SAMA_*` continuent de fonctionner.
- Dossier par défaut : `ani-dl` dans le dossier Vidéos du système. Aujourd'hui l'app écrit dans le dossier courant ; au premier lancement elle explique le changement et permet d'ajouter d'autres dossiers. Rien n'est déplacé. (choix de Claude)
- **Clé TMDB :** variable `TMDB_TOKEN`, sinon fichier séparé dans le dossier de configuration, lisible par l'utilisateur seul. Saisie masquée dans l'app, vérifiée avant enregistrement, jamais écrite dans les journaux ni dans le dépôt.
- **Identité d'un épisode :** anime + saison + numéro, sans la langue. Un épisode vu en streaming reste vu une fois téléchargé. L'anime et la saison sont identifiés par leur adresse sur la source (`slug`, `saison1`) ; pour un dossier inconnu de la source, par son nom. Le lien entre dossier et source est enregistré au téléchargement, et les positions suivent si le lien est créé plus tard. (choix de Claude)
- Sous Windows, les réglages vont dans le dossier de configuration du système ; ailleurs, `~/.config/ani-dl` est conservé.
- Historique, positions et associations TMDB : fichiers JSON dans le dossier de données du système, écrits de façon atomique. Un fichier illisible est mis de côté et signalé, pas écrasé. (choix de Claude)
- Une seule instance gère les téléchargements ; une seconde s'ouvre normalement mais l'indique et n'en lance pas. (choix de Claude)

## Technique (choix de Claude)

- `ratatui` 0.30 et `ratatui-image` 12.0 (la 13 est encore en préversion), sans ses options par défaut si elles exigent une bibliothèque native, pour que `cargo install` et la CI restent simples.
- Boucle d'événements unique qui possède l'état ; threads et canaux pour le réseau, les images et `yt-dlp`. `reqwest` bloquant est conservé, sans `tokio`.
- Unités séparées : état et navigation, rendu, client TMDB, bibliothèque, file de téléchargements, lecteur, stockage. Le rendu ne fait ni réseau ni disque.
- Le trait `Source` évolue pour transmettre le libellé et l'identifiant de chaque saison, et le vrai numéro de chaque épisode (aujourd'hui, un épisode manquant décale tous les suivants). `inquire`, `spinners`, `indicatif` et `threadpool` sont retirés s'ils ne servent plus.
- Un panic ou `Ctrl-C` restaure toujours le terminal.

## Tests

- Navigation testée sans terminal : événement en entrée, état en sortie. Rendu de chaque onglet vérifié avec le terminal de test de `ratatui`.
- TMDB et source : serveur local existant (`src/test_server.rs`), aucun appel réel.
- Téléchargements et lecture : faux `yt-dlp` et `mpv` fournis par les tests, y compris absents, en échec ou interrompus.
- Images : vérification manuelle dans Ghostty et kitty.
- Tant que la source est bloquée, streaming et téléchargement ne sont vérifiés qu'avec le faux serveur et le faux `yt-dlp`, pas en conditions réelles.

## Livraison

1. **Interface, Bibliothèque, Téléchargements,** lecture avec reprise, `doctor`. La fiche s'affiche sans TMDB.
2. **TMDB :** clé, fiches, affiches, tendances, « Où regarder », association corrigée.
3. **Ergonomie :** « Reprendre » sur l'Accueil, `ani-dl <recherche>`, `ani-dl continue`, souris, petits terminaux, et identité visuelle « hacker et anime » demandée le 22 décembre 2026 (détail dans le plan de l'étape 3).

Chaque étape est utilisable seule et a son propre plan. En étape 1, l'Accueil contient seulement « Derniers ajouts », et la Recherche n'interroge que la source.

## Laissé au constructeur

Palette exacte, découpage en fichiers, bibliothèques secondaires (arguments, TOML, corbeille, dossiers système), mécanisme de position de `mpv`.
