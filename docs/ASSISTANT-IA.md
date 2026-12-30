# Préparer ses lumières avec une IA : mode d'emploi

Vous pouvez demander à un assistant comme Claude ou ChatGPT de travailler directement dans LumiDMX,
en lui parlant normalement :

> « Crée une ambiance bleue et calme avec mes lyres. »
>
> « Prépare un show pour ce morceau, plutôt rock, avec un gros impact au refrain. »

L'assistant regarde votre matériel, crée les scènes et les cale sur la musique. Vous vérifiez, vous
corrigez en discutant, et tout reste modifiable à la main. Aucune connaissance en programmation
n'est nécessaire : il faut seulement faire un réglage, une fois.

## Ce qu'il vous faut

- **LumiDMX installé** sur l'ordinateur.
- **L'application de bureau** de l'assistant, **sur le même ordinateur**. Le site web et
  l'application du téléphone ne conviennent pas : ils ne peuvent pas joindre LumiDMX.

| Assistant | Fonctionne avec | Ne fonctionne pas avec |
|---|---|---|
| Claude | l'application de bureau [Claude](https://claude.com/download) | claude.ai dans le navigateur, le téléphone |
| ChatGPT | l'application de bureau ChatGPT | chatgpt.com dans le navigateur, le téléphone |

Vous hésitez ? Prenez Claude : c'est avec lui que LumiDMX a été essayé. La méthode pour ChatGPT vient
de la documentation d'OpenAI et n'a pas encore été essayée avec LumiDMX.

## Brancher l'assistant

**1.** Ouvrez une fois l'application Claude ou ChatGPT, connectez-vous à votre compte, puis **quittez-la
complètement**. Fermer la fenêtre ne suffit pas toujours : sous Windows, clic droit sur son icône près
de l'horloge, puis Quitter.

**2.** Dans LumiDMX, sur le même ordinateur, ouvrez l'onglet **Projet** et cliquez sur **Connecter une IA**.

**3.** Cliquez sur **Connecter** à côté de votre assistant. LumiDMX s'ajoute à ses réglages, sans toucher
aux autres, et garde une copie de l'ancien fichier (même nom, suivi de `.avant-lumidmx`).

**4.** Rouvrez l'assistant, LumiDMX étant toujours lancé. Le voyant passe au **vert** quand il est relié.
Avec ChatGPT, il peut falloir commencer une conversation.

Le panneau propose aussi des demandes toutes prêtes à copier. **Déconnecter** retire LumiDMX des
réglages de l'assistant.

Si l'assistant est « introuvable » alors qu'il est installé, réglez-le [à la main](#régler-à-la-main).

## Premier essai

Commencez par une question qui ne change rien :

> « Regarde mon installation dans LumiDMX et décris-moi mes projecteurs. »

L'assistant peut demander l'autorisation d'utiliser LumiDMX : acceptez. S'il cite vos projecteurs,
tout est en place. Essayez ensuite :

> « Crée une scène rouge à 50 % avec tous mes PAR et montre-la-moi. »

La scène apparaît dans l'onglet **Scènes**. Vous n'avez pas le matériel branché ? Ouvrez l'onglet
**3D** pour voir le résultat.

### D'autres demandes utiles

- « Oriente les lyres vers le public et montre-moi. » Puis, une fois que c'est bon : « Enregistre cette
  position sous le nom “public”. »
- « Refais la scène Refrain en plus chaud, avec un mouvement plus lent. »
- « J'ai deux projecteurs neufs. Voici la notice : ajoute-les à mon installation. »
- « Mets les scènes du premier morceau sur la page 2 de la vue Live, dans l'ordre. »
- « Annule ta dernière modification. »

### Partir d'un plan de feu

Joignez votre plan (PDF, photo nette ou tableau) à la conversation et demandez :

> « Voici mon plan de feu. Fais le patch et une première vue 3D dans LumiDMX. Montre-moi d'abord ce que
> tu as relevé, sans rien modifier. »

L'assistant dresse la liste des appareils et de leurs adresses, vous la validez, puis il patche, crée
les groupes et construit la salle : scène, ponts, projecteurs. Regardez le résultat dans l'onglet
**3D** et corrigez en discutant (« le pont de face est à 5 m, pas 4 »).

- **Relisez les adresses** avant de valider : un chiffre mal lu sur une photo est vite arrivé. Un
  tableau de patch est plus sûr qu'un dessin.
- **Donnez le mode DMX** de chaque appareil (son nombre de canaux) s'il n'est pas sur le plan.
- **Donnez les hauteurs** : un plan vu de dessus ne les montre pas. Sinon, l'assistant prend des
  valeurs courantes et doit vous le dire.

Certains assistants proposent cette demande toute prête : « Partir d'un plan de feu ».

### Un show sur une musique

1. Dans LumiDMX, onglet **Timeline**, créez une timeline et choisissez le fichier audio (MP3, WAV ou FLAC).
2. Demandez : « Prépare un show pour ce morceau. Montre-moi d'abord son découpage. »
3. Validez le découpage (intro, couplets, refrains), puis laissez l'assistant composer.
4. Lancez la lecture, regardez, et dites ce que vous voulez changer.

Donnez le style et vos envies : « rock, mouvements lents, blanc sur les accents » marche bien mieux
que « fais un beau show ».

## Garder la main

- **Enregistrez votre projet avant** une grosse demande (Ctrl+S).
- **Revenir en arrière** : demandez à l'assistant d'annuler. Il peut remonter plusieurs étapes, tant
  que LumiDMX n'a pas été fermé. Si vous avez modifié le projet à la main entre-temps, il vous
  préviendra : annuler effacerait aussi vos changements.
- **Avant un spectacle**, activez le **Mode spectacle** (onglet **Projet**) : l'assistant ne peut
  plus rien modifier ni allumer.
- **Vos fichiers audio restent sur votre ordinateur** : c'est LumiDMX qui les analyse. L'assistant
  reçoit le résultat (tempo, découpage), ainsi que les noms de vos scènes et de vos projecteurs.

## Régler à la main

Inutile si le bouton **Connecter une IA** a fonctionné.

### Claude

**1. Lancez LumiDMX**, puis l'application Claude.

**2. Ouvrez le fichier de réglages de Claude.** Dans les réglages de l'application (**Settings**),
section **Developer**, cliquez sur **Edit Config**. Le dossier s'ouvre sur un fichier nommé
`claude_desktop_config.json`. Sous Windows, certaines versions de Claude en lisent un autre : si rien
n'apparaît ensuite, passez par le bouton **Connecter une IA**, qui trouve le bon.

**3. Ouvrez ce fichier avec le Bloc-notes** (clic droit › Ouvrir avec › Bloc-notes ; TextEdit sur
Mac). S'il est vide ou ne contient que `{}`, remplacez tout par ceci :

Windows :

```json
{
  "mcpServers": {
    "lumidmx": {
      "command": "C:\\Program Files\\LumiDMX\\lumidmx.exe",
      "args": ["--mcp"]
    }
  }
}
```

Mac :

```json
{
  "mcpServers": {
    "lumidmx": {
      "command": "/Applications/LumiDMX.app/Contents/MacOS/lumidmx-engine",
      "args": ["--mcp"]
    }
  }
}
```

Sous Windows, les `\\` doublés sont voulus : ne les remplacez pas par un seul.

> **Le fichier contient déjà du texte ?** Ne l'effacez pas, ce sont vos autres réglages. Copiez tout
> son contenu dans une conversation avec Claude, avec le bloc ci-dessus, et demandez : « Ajoute ce
> réglage à mon fichier sans rien enlever. » Collez ensuite sa réponse dans le fichier. Si vous y
> voyez un mot de passe ou une clé, masquez-le avant de copier.

**4. Enregistrez**, puis **quittez complètement Claude** et rouvrez-le. Fermer la fenêtre ne suffit
pas : sous Windows, clic droit sur l'icône de Claude près de l'horloge, puis Quitter.

**5. Vérifiez.** Dans une nouvelle conversation, cliquez sur le **+** sous la zone de texte, puis
**Connectors** : `lumidmx` doit être dans la liste.

### ChatGPT

**1. Lancez LumiDMX**, puis l'application de bureau ChatGPT.

**2.** Ouvrez **Settings**, puis **MCP servers**, et cliquez sur **Add server**.

**3.** Remplissez :

| Champ | À saisir |
|---|---|
| Nom | `lumidmx` |
| Type | **STDIO** |
| Commande (Windows) | `C:\Program Files\LumiDMX\lumidmx.exe` |
| Commande (Mac) | `/Applications/LumiDMX.app/Contents/MacOS/lumidmx-engine` |
| Argument | `--mcp` |

Ici, les `\` sont simples.

**4.** Enregistrez, puis cliquez sur **Restart**.

**5. Vérifiez** : tapez `/mcp` dans la zone de texte, `lumidmx` doit apparaître.

Vous ne trouvez pas **MCP servers** ? Mettez l'application à jour. Si le menu n'y est toujours pas,
votre version ne le propose pas : utilisez Claude.

## Ça ne marche pas

| Problème | À vérifier |
|---|---|
| Le voyant reste orange, ou `lumidmx` n'apparaît pas | L'assistant a-t-il été quitté complètement, puis rouvert ? |
| Claude affiche une erreur de configuration | Une virgule, une accolade ou un guillemet manque dans le fichier. Recopiez le bloc en entier |
| Le programme est introuvable | LumiDMX est installé ailleurs. Sous Windows : clic droit sur son raccourci › Ouvrir l'emplacement du fichier, et reprenez ce chemin (avec `\\` pour Claude) |
| « Moteur LumiDMX injoignable » | Lancez LumiDMX vous-même, puis reposez la question |
| L'assistant répond sans regarder LumiDMX | Commencez par « Avec LumiDMX, … » et vérifiez que vous êtes dans l'application de bureau |
| Il dit qu'il n'a pas le droit de modifier | Le **Mode spectacle** est actif : désactivez-le dans l'onglet **Projet** |

Toujours bloqué ? Ouvrez une [demande d'aide](https://github.com/sebsegard/LumiDMX/issues) en
précisant votre système, l'assistant utilisé et le message affiché.

---

Autres assistants (Gemini CLI, Copilot dans VS Code, Cursor, LM Studio) et détails techniques :
[MCP.md](MCP.md).
