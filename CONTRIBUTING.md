# Contribuer à LumiDMX

Merci de l'intérêt que tu portes à LumiDMX ! C'est un projet personnel, maintenu sur le temps
libre : les retours sont les bienvenus, mais **chaque modification est relue et validée par le
mainteneur** avant d'être intégrée. Rien n'est fusionné automatiquement.

## Signaler un bug

Ouvre une [issue « Bug »](https://github.com/sebsegard/LumiDMX/issues/new/choose) en précisant :

- la version de LumiDMX (affichée au démarrage, ou nom du fichier téléchargé) ;
- le système (Windows, Linux, macOS) et la façon dont tu l'as installé ;
- le matériel concerné : interface DMX (Open DMX, Art-Net…), contrôleurs MIDI ;
- les étapes pour reproduire, ce que tu attendais et ce qui s'est passé ;
- si possible, les messages affichés dans la fenêtre du moteur (console).

Avant d'ouvrir une issue, vérifie qu'elle n'existe pas déjà.

## Proposer une idée

Ouvre une [issue « Idée / amélioration »](https://github.com/sebsegard/LumiDMX/issues/new/choose).
Décris le besoin (ce que tu veux faire en régie) plutôt que la solution technique : cela aide à
trouver la bonne façon de l'intégrer.

## Proposer une modification (pull request)

1. **Ouvre d'abord une issue** pour en discuter, surtout pour un changement important : cela évite
   de travailler pour rien si l'idée ne correspond pas à la direction du projet.
2. Crée une copie du dépôt (*fork*), puis une branche à partir de `main`.
3. Fais des changements ciblés : une PR = un sujet.
4. Vérifie que tout compile et que les tests passent (voir ci-dessous).
5. Ouvre la PR vers `main` en expliquant le quoi et le pourquoi, et comment tu l'as testé.

Le mainteneur relit chaque PR ; il peut demander des modifications, la reprendre ou la refuser.
Les vérifications automatiques (GitHub Actions) ne se lancent sur une PR extérieure qu'après son
approbation.

### Compiler et tester

Prérequis : [Rust](https://rustup.rs) stable et [Node.js](https://nodejs.org) 20 ou plus
(sous Linux, aussi `libasound2-dev` et `pkg-config`).

```sh
cd web
npm ci
npm run build      # l'interface doit être compilée avant le moteur
cd ..
cargo test --release
cargo build --release
```

Le fonctionnement interne est décrit dans [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### Conventions

- **Français** pour l'interface, les messages, les commentaires et la documentation.
- Toute nouvelle logique du moteur s'accompagne d'un test (`cargo test`).
- Svelte 5 avec les runes (`$state`, `$derived`, `$effect`, `$props`).
- Ce qui appartient au projet (scènes, timelines, mappings MIDI…) va dans le fichier de projet ;
  ce qui est propre à la machine va dans le dossier de données.
- Fins de ligne LF (imposées par `.gitattributes`).
- Ne jamais committer le dossier `data/` (projets, clés TLS, fichiers audio).

## Licence

LumiDMX est distribué sous licence [GPL-3.0-or-later](LICENSE). En proposant une contribution,
tu acceptes qu'elle soit publiée sous cette même licence.
