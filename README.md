# SCHÉMALIO — application de bureau (KORXIA Solutions)

Application installable Mac (`.dmg` universel : puce Apple + Intel) et Windows (`.exe`) qui affiche
**le fichier SCHÉMALIO tel qu'il est livré** et y ajoute, autour, ce qu'un navigateur ne fait pas.

## Principe

- `web/index.html` = le fichier SCHÉMALIO **sans aucune retouche** (le moteur de schémas évolue à part).
  `web/SOURCE.txt` indique la version et l'empreinte du fichier intégré.
- `desktop/bridge.js` = le pont injecté avant le chargement de la page :
  - `window.KORXIA_DESKTOP` (mode `preview` à l'étape S1, `production` avec la licence à l'étape S2) ;
  - « Enregistrer sous » à la place du téléchargement du navigateur ;
  - lecteur PDF embarqué (`web/korxia/`, pdf.js 3.11.174) : l'import de rapports PDF marche hors ligne.
- `src-tauri/` = l'application (Tauri 2, Rust). Identifiant : `fr.korxia-solutions.schemalio`
  (ne jamais le changer : les réglages et la bibliothèque de symboles des utilisateurs y sont rattachés).

## Intégrer une nouvelle version de SCHÉMALIO

```sh
sh scripts/mettre-a-jour-html.sh "/chemin/vers/SCHEMALIO_V3.9.12_….html"
```

Le script copie le fichier tel quel, aligne la version de l'application sur celle de SCHÉMALIO
(`APP_VERSION`) et prévient si un point de branchement a disparu (`KORXIA_DESKTOP`, `browserDownload`,
chargement du lecteur PDF).

## Construire les installateurs

GitHub → onglet **Actions** → **Construire SCHÉMALIO** → **Run workflow**. Les installateurs sont
téléchargeables en bas de la page de l'exécution (« Artifacts »), avec leurs empreintes SHA-256 dans
le journal. Un tag `v3.9.11` déclenche aussi la construction.

## Installer une version de test (non notarisée)

- **Mac** : ouvrir le `.dmg`, glisser SCHEMALIO dans Applications. Au premier lancement, macOS refuse
  (développeur non vérifié) : **Réglages Système → Confidentialité et sécurité → Ouvrir quand même**.
  La notarisation Apple (étape S3) supprimera ce message.
- **Windows** : lancer l'installateur ; si SmartScreen s'affiche, **Informations complémentaires →
  Exécuter quand même** (certificat de signature Windows prévu avant la commercialisation).

## Étapes

- **S1** — application sans licence : fenêtre, Enregistrer sous, lecteur PDF hors ligne, installateurs.
- **S2** — licence KORXIA : clé, connexion, places, tolérance de coupure, emprunt hors ligne,
  émetteur du cartouche fourni par la licence.
- **S3** — mises à jour automatiques signées, notarisation Apple, recette, pilote CTE.
