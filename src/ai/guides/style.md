# Guide de style : composer un show lumière avec LumiDMX

Ce guide parle de **rôles** (lyre spot, lyre wash, PAR / wash fixe, barre à cellules, blinder,
stroboscope), jamais de modèles : vérifier dans `get_rig` ce que l'utilisateur possède vraiment et
adapter. Un rôle absent se remplace par le plus proche (pas de blinder : PAR en blanc plein ; pas
de lyres : barres et PAR font tout le travail).

## Méthode

1. **Écouter avant d'éclairer** : `analyze_audio`, puis faire valider par l'utilisateur le tempo,
   le premier temps et la structure (intro, couplets, refrains, pont, solo, final). Le genre et
   l'énergie décident du style, pas l'inverse.
2. **Une palette par morceau** : 2 ou 3 couleurs dominantes, plus le blanc pour les impacts.
   Couplets plus sobres et plus froids, refrains plus chauds et plus pleins.
3. **Une scène par idée**, rangée dans un dossier du morceau (`TimeLine/<titre>`) : fond,
   couplet, refrain, pont, impact, final. Les réutiliser sur la timeline plutôt que d'en créer
   une par mesure.
4. **Construire en couches sur la timeline** : un fond qui dure (piste haute, ex. 3), les
   sections (piste 1 ou 2), les accents courts (piste 0, prioritaire). Les intensités se
   cumulent (HTP), les couleurs et positions de la piste la plus basse gagnent.
5. **Vérifier** : `get_timeline`, puis `preview` à quelques dates clés (début de refrain, impact,
   final) et ajuster.

## Selon le genre

### Rock, pop-rock, variété (tempo humain, guitares, batterie)
- **Tableaux plutôt fixes** : les lyres posées sur une position, un gobo, une couleur ; ça bouge
  peu et lentement.
- **Mouvements lents** : 8 à 16 temps par cycle, amplitude réduite (`size` 0,2 à 0,35). Jamais de
  cercles rapides sur les refrains.
- **Chenillards sur 2 à 4 temps** pour les PAR et les cellules des barres, pas sur chaque temps.
- **Impacts sur les accents** (coups de riff, breaks, « boum boum clap ») : clip court en blanc
  plein (blinders, ou tout en blanc) sur la piste 0, 1 à 2 temps, sans fondu d'entrée, petit
  fondu de sortie.
- **Solo de guitare** : un faisceau (lyre spot en blanc, serré) sur le guitariste si une position
  nommée existe, le reste en retrait.
- Strobe réservé aux climax (final, dernier refrain), quelques mesures au plus.

### Électro, trance, dance (tempo fixe, kick régulier)
- **Pulsation sur le kick** : forme `chase` (attaque sur le temps puis décroissance), cycle de
  1 temps, `spread` 0 pour que tout frappe ensemble, ou 1 pour un chenillard qui court. Pas
  `pulse` (son maximum tombe au milieu du temps, à contretemps).
- **Mouvements rapides** sur les montées et les drops : 2 à 4 temps, amplitude plus grande.
- **Montée** (build-up) : intensité qui grimpe, chenillard qui accélère d'une section à l'autre
  (4 temps → 2 → 1), couleurs qui se resserrent ; **drop** : tout en même temps, couleurs vives,
  strobe ou blinders sur le premier temps.
- Couleurs saturées, changements à la mesure ou aux 2 mesures.

### Ballade, acoustique, orchestral
- **Fondus longs** (2 à 8 s) entre les scènes, peu ou pas de mouvement.
- Couleurs chaudes ou pastel, intensités modérées, contre-jour (lyres wash dans le dos des
  musiciens) plutôt que face.
- Les crescendos se traduisent par des montées d'intensité, pas par du mouvement.

### Hip-hop, funk
- Accents sur la caisse claire (temps 2 et 4), couleurs franches, mouvements courts et nets
  (`onOff`, `chase` sur 2 temps).

## Règles communes

- **Le noir est un effet** : un silence ou un break se marque par un noir (ou presque), la reprise
  n'en est que plus forte.
- **Ne pas tout allumer tout le temps** : garder de la réserve pour les refrains et le final.
- **Blinders et strobe** : pour les accents et les climax uniquement, ils éblouissent le public.
- **Faisceaux vers le public** : seulement avec une position nommée validée par l'utilisateur
  (`save_position`), jamais à l'aveugle. Le sens du tilt dépend de l'accrochage (une lyre tête en
  bas inverse le tilt).
- **Fondus** : sans fondu sur les impacts (attaque nette), 0,3 à 1 s entre sections d'un morceau
  rythmé, plusieurs secondes sur une ballade.
- **Fin du morceau** : un final franc (tout en blanc ou en couleur du refrain) puis noir sur la
  dernière note, ou un fondu au noir si le morceau s'éteint.
