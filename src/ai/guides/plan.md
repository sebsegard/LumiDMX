# Partir d'un plan de feu : patch et vue 3D

Objectif : à partir du plan fourni par l'utilisateur (PDF, photo, tableau), patcher les appareils et
construire une première vue 3D. Le plan ne dit pas tout : ne jamais combler un manque en silence.

## 1. Relever ce qui est écrit

Dresser un tableau, une ligne par appareil : repère du plan, marque et modèle, **mode DMX ou nombre de
canaux**, univers, adresse, support (pont, pied, sol), position le long du support, usage ou couleur
notée. Puis la salle, la scène, les ponts : dimensions, hauteurs, échelle.

- Un chiffre illisible ou ambigu (1 / 7, 3 / 8, 0 / 6) : le signaler, ne pas le deviner.
- Contrôle : l'écart entre deux adresses qui se suivent sur des appareils identiques vaut en général
  le nombre de canaux du mode. Un écart plus petit révèle une erreur de lecture ou de mode.
- Univers absent du plan : univers 1, en le disant. Le premier univers est le numéro 1 ; certains
  plans comptent à partir de 0 (Art-Net) : demander.
- Montrer ce tableau et **attendre l'accord** de l'utilisateur avant de modifier quoi que ce soit.

## 2. Poser les questions groupées

Demander en une fois ce qui manque vraiment : modes DMX, hauteur des ponts, taille de la scène, lyres
accrochées ou posées. Si l'utilisateur ne sait pas, proposer une valeur courante (pont à 4 ou 5 m,
scène haute de 0,6 à 1 m) et la noter comme **supposée**.

## 3. Patcher

- `get_rig` d'abord : ne pas repatcher ce qui existe déjà.
- `search_fixtures` pour chaque modèle. Absent : demander la notice et créer la définition
  (`get_guide fixtures`). Ne pas prendre un modèle « ressemblant » sans l'accord de l'utilisateur.
- `patch_fixtures` avec `addresses` (dans l'ordre du plan) et `names` (les repères du plan) : un appel
  par modèle et par mode, `dry_run` d'abord. Un groupe par type ou par emplacement (« Lyres contre »).
- Même numéro sur plusieurs appareils identiques : normal, ils réagissent ensemble ; répéter l'adresse
  dans `addresses`.
- PAR et PC traditionnels : gradateur (`generic/dimmer`), un canal par numéro.
- Adresse occupée : relire le plan, ne pas décaler.

## 4. Construire la salle

`get_stage` donne le repère : x à droite vu du public, y en hauteur, z vers le public, 0 au centre de
la salle, fond de salle à −profondeur / 2.

- Un plan est souvent dessiné **vu de dessus, public en bas** : la droite du plan est alors x positif et
  le bas du plan z positif. S'il est dessiné dans l'autre sens, tout inverser. « Cour » = droite vue
  du public, « jardin » = gauche.
- Mesurer avec l'échelle ou une cote connue. Sans échelle, garder les proportions et le dire.
- `set_stage` : la salle, la scène (`deck`), les ponts (`truss`, pos y = hauteur du **dessous** du pont),
  les tours, les pieds, puis le public (`crowd`). Donner des noms clairs : ils servent à placer les
  projecteurs. Un pont qui va du fond vers le public a `rot` [0, 90, 0].
- Aucun type ne convient (harpe, pupitre d'orateur…) : `save_shape` en crée un avec quelques pièces
  simples ; il apparaît aussi dans la liste de l'onglet 3D. Le dire à l'utilisateur.
- Si un plateau existe déjà, demander avant de le remplacer (`replace`).
- Rester simple : inutile de dessiner un décor que le plan ne montre pas.

## 5. Placer les projecteurs

`place_fixtures`, une ligne par support : `on` = nom du pont, `positions` = distances en mètres depuis
le **centre** du pont (négatif = gauche vue du public), dans l'ordre des fixtures. Sans `positions`,
elles sont réparties sur toute la largeur.

- Sur un pont ou un pied en T : accrochées dessous (tête en bas). Au sol ou sur un praticable : posées.
- Projecteurs fixes : `aim` = « scène », « public », « bas », « haut », un élément, ou [x, y, z]. Par défaut,
  ceux en hauteur visent la scène et les blinders visent le public.
- Têtes motorisées : elles visent par pan / tilt, pas par `aim`. Les positions utiles se règlent ensuite
  (`save_position`), après vérification du sens avec l'utilisateur.

## 6. Vérifier et rendre compte

- `not_placed` doit être vide, ou expliqué.
- Terminer par trois listes courtes : ce qui vient du plan, ce qui est **supposé** (hauteurs, sens, modes),
  ce qui reste à vérifier sur place.
- Inviter l'utilisateur à ouvrir l'onglet 3D. `undo` revient en arrière.
