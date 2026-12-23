# Plugins natifs XIVSim

Installe la bibliothèque du même système, de la même architecture et de la même
compilation que le client. Au démarrage, le client parcourt la racine de l’exécutable
puis plugins/ et plugin/ par ordre de nom, sans descendre dans les sous-dossiers.
Le premier exemplaire de chaque identifiant est retenu. Ferme le simulateur
avant de remplacer ou retirer une bibliothèque. Les réglages restent dans settings.json.

**Un module natif peut exécuter du code dès son chargement.** Installe seulement
des bibliothèques de confiance. La vérification de compatibilité ne certifie pas
leur provenance. L’option --no-plugins empêche tout chargement normal. Les packs
de combat, les répertoires de travail et les téléchargements réseau ne sont
pas des sources de plugins. Le client Web ne charge pas de bibliothèque native.

## Construire un plugin

Utilise une crate cdylib dépendant de xivsim-plugin-api. Implémente Plugin et
exporte une fonction renvoyant Descriptor via xivsim_plugin_api::export_plugin!(descriptor).
Donne au plugin un identifiant stable, utilisé pour ses réglages et sa fenêtre F5.
Le module reçoit une vue en lecture seule du combat et du groupe, un contexte
egui et les services du client. Ne conserve pas les emprunts entre deux appels.
Le constructeur doit rester inactif jusqu’à la première mise à jour en combat.
Voir [le plugin de référence](../app/src/lemegeton/mod.rs).

Construis le client et les plugins ensemble avec le même compilateur Rust, les
mêmes dépendances et les mêmes options. L’interface d’échange Rust est interne.
La sonde C xivsim_sdk_v1 précède toute création d’objet Rust. Reconstruis les
modules à chaque changement de version du client ou de son SDK.

    cargo build --release --target-dir target-review -p xivsim-app -p xivsim-plugin-lemegeton

Dans target-review/release, distribue le client seul. Renomme séparément la bibliothèque.

| Système | Fichier produit | Nom à installer |
| --- | --- | --- |
| Windows | xivsim_plugin_lemegeton.dll | lemegeton.xivplugin.dll |
| Linux | libxivsim_plugin_lemegeton.so | lemegeton.xivplugin.so |
| macOS | libxivsim_plugin_lemegeton.dylib | lemegeton.xivplugin.dylib |

Pour contrôler une installation sans rendu ni son, lance xivsim --check-plugins
suivi des identifiants attendus en ordre alphabétique. Sans identifiant, la
commande attend un client vide. Elle charge réellement les plugins locaux et
renvoie 0 si la liste correspond.
