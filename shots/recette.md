# Catalogue fonctionnel de recette Palotin

Les statuts historiques sont conservés comme indication de maturité, non comme preuve qu'un parcours complet est automatisé.

## P0 — Intégrité et sécurité

| ID | Scénario | Attendu essentiel | Maturité initiale |
|---|---|---|---|
| REC-DATA-01 | Écriture acquittée, arrêt normal, redémarrage | Toute écriture acquittée est retrouvée | À automatiser en intégration |
| REC-DATA-02 | WAL tronqué, nouvelles écritures, second redémarrage | Queue invalide isolée ; nouvelles écritures durables | Unitaire présent, processus à automatiser |
| REC-DATA-03 | CRC invalide / corps incomplet | Rejeu arrêté au premier enregistrement invalide | Intégration à compléter |
| REC-DATA-04 | Transaction multi-cubes | Visibilité atomique après validation et redémarrage | À automatiser |
| REC-DATA-05 | Dry-run puis annulation | Aucune valeur ni entrée d'historique durable | À automatiser |
| REC-DATA-06 | Échec checkpoint / fermeture tranche | Pas de divergence silencieuse ; fermeture annulée en cas d'échec disque | Injection d'échec à compléter |
| REC-DATA-07 | Export concurrent lectures/écritures | Photographie cohérente, aucune perte, pas de blocage global injustifié | À automatiser et mesurer |
| REC-SEC-01 | Mot de passe faible/mal formé ou empreinte hors bornes | Refus de session et coût borné | Tests présents, intégration à faire |
| REC-SEC-02 | Connexions concurrentes avec empreinte coûteuse | Les requêtes indépendantes continuent | À automatiser et mesurer |
| REC-SEC-03 | Désactivation/suppression/renommage utilisateur connecté | Désactivation : toutes les sessions invalidées à la fin de la requête (REC-SEC-004) ; suppression/renommage à compléter | Partiel |
| REC-SEC-04 | Changement de mot de passe utilisateur connecté | Toutes les sessions fermées ; ancien mot de passe refusé, nouveau accepté (REC-SEC-004) | Couvert dans la fixture native |
| REC-SEC-05 | Droits lecture/écriture/zéro/consolidation/restrictions | Droits explicites ; écrire zéro exige Delete | Fixture partielle, E2E à compléter |
| REC-SEC-06 | Clé API restrictive | Une clé write ne dépasse pas les droits lecture seule de son utilisateur ; révocation ferme ses sessions (REC-SEC-004) | Couvert dans la fixture native |
| REC-SEC-07 | Fuite de secrets logs/erreurs/arguments/fichiers | Mot de passe et clé absents du manifeste et du fichier de clés ; logs/erreurs/arguments à couvrir | Partiel |
| REC-SEC-08 | Portée réseau et HTTP | Défauts sûrs ; limites non chiffrées explicitement signalées | Partiel / à arbitrer |

## P1 — Exactitude métier, tranches, API et clients

| ID | Scénario | Attendu essentiel | Maturité initiale |
|---|---|---|---|
| REC-SLICE-01 | Fermer une tranche puis écrire dans une cellule couverte | Écriture refusée ; valeurs numériques et texte figées | Tests présents, recette à faire |
| REC-SLICE-02 | Renommer un élément cité par une tranche | Protection maintenue sur le même identifiant | À automatiser |
| REC-SLICE-03 | Supprimer un élément couvert | Suppression refusée | À automatiser |
| REC-SLICE-04 | Ajouter un enfant à un consolidé fermé | Nouvelle cellule couverte | À automatiser |
| REC-SLICE-05 | Modifier poids/type ou retirer un enfant couvert | Modification structurelle refusée | À automatiser |
| REC-SLICE-06 | Tranche non résoluble | Échec fermé : écriture du cube bloquée | À automatiser |
| REC-SLICE-07 | Rafraîchir photographie | Remplacement atomique ; échec conserve l'ancienne | API à automatiser |
| REC-SLICE-08 | Plusieurs tranches et priorités | Aucune faille de couverture ; valeurs correspondant à la fermeture | À compléter après scénario de référence |
| REC-SUB-01 | Pick lists locales/globales enregistrées puis relues | Définition et sélection identiques ; portée locale isolée, globale protégée | Fixture moteur présente, API à faire |
| REC-SUB-02 | Filtre d'attribut | Résultat exact, indépendant des IDs techniques | Fixture présente, cas à étendre |
| REC-RULE-01 | Règle sur cellule non vide | Valeur exacte et règle persistée | Fixture moteur présente |
| REC-API-01 | Même opération API v2 et MCP | Même résultat et mêmes contrôles de droits | À automatiser |
| REC-API-02 | Capacités et version contrat | Détection stable, sans dépendance au nom serveur | Tests à compléter |
| REC-API-03 | Diagnostics FR/EN | Texte localisé ; codes et structure JSON identiques | E2E à automatiser |
| REC-API-04 | Requête invalide/session expirée/droit refusé | Erreur typée stable, sans fuite interne | À automatiser |
| REC-API-05 | SSE après écriture durable | Événement après synchronisation WAL | À automatiser |
| REC-CLIENT-01 | DATAC groupé 10 000 cellules | Équivalence DATA/DATAC vérifiée sur les 31 350 résultats de ces fonctions (plus MA.ENAME), sans erreur, résultat vide ni état transitoire (PERF-XL-001) ; réactivité interactive à mesurer | Couvert partiellement par PERF-XL-001 |
| REC-CLIENT-02 | Écriture puis invalidation ciblée cache | Cube modifié actualisé, autres cubes préservés | À automatiser sur serveur de recette isolé |
| REC-CLIENT-03 | Reconnexion après indisponibilité | Excel non figé, erreur lisible, reprise contractuelle | À automatiser sur serveur de recette isolé |
| REC-I18N-01 | Langue Modeller et relance | UI conforme, auto suit Windows | CI + contrôle écran |
| REC-I18N-02 | Langue Excel au démarrage | Ruban, aides et messages cohérents ; fonctions stables | Excel réel |
| REC-I18N-03 | Logs sous client FR/EN | Logs techniques toujours anglais | Test ciblé |

### Protocole des recettes Excel restant à exécuter

- **REC-CLIENT-02** : sur un serveur de recette isolé, ouvrir un classeur de contrôle qui lit deux cubes. Modifier une cellule du premier via l'API, attendre l'événement d'invalidation, puis vérifier que le premier cube est actualisé et que le second conserve sa valeur et son cache. Ne pas utiliser `MA.CLEAR_CACHE` comme substitut à l'invalidation ciblée.
- **REC-CLIENT-03** : sur ce même environnement isolé, arrêter le processus serveur, lancer un recalcul Excel et vérifier qu'Excel reste `Ready`, que l'erreur est lisible et que le délai reste borné. Redémarrer le serveur, recalculer et vérifier le retour des valeurs sans redémarrer Excel ni purger manuellement le cache.
- **REC-I18N-02** : lancer des processus Excel séparés avec des configurations XLL de test en français puis en anglais ; vérifier ruban, aides, messages et stabilité des formules. Ne pas modifier la configuration XLL utilisée par le poste courant.

Ces trois recettes exigent un serveur et une configuration XLL isolés. Le serveur de test actuellement actif n'a pas été arrêté ni modifié pendant cette campagne.

## P2 — Performance et exploitation

| ID | Scénario | Attendu essentiel | Maturité initiale |
|---|---|---|---|
| REC-PERF-01 | Vue 60 000 cellules | Cible historique < 5 s à reproduire sur machine de référence | À revalider |
| REC-PERF-02 | Import 31 000 lignes | Cible historique < 30 s, résultat exact et rejets exhaustifs | À revalider |
| REC-PERF-03 | 10 336 DATAC | Mesure reproductible ; anciennes valeurs comparatives à revalider | À refaire |
| REC-PERF-04 | PBKDF2 600 000 itérations | Durée acceptable sans bloquer requêtes concurrentes | À mesurer |
| REC-PERF-05 | Concurrence lecture/écriture | Débit et latences stables | À définir |
| REC-PERF-06 | Mémoire, disque, démarrage | Mesures reproductibles ; seuils à arbitrer | À définir |
| REC-OPS-01 | Installation/mise à niveau/désinstallation | Opérations reproductibles, données préservées selon contrat | Windows requis |
| REC-OPS-02 | Instances isolées | Data, ports et réglages distincts | À automatiser |
| REC-OPS-03 | Backup/restore | Données, structure et historique cohérents | À automatiser |
| REC-OPS-04 | Archive froide historique | Archivage sans perte, lecture à la demande, dates préservées | À compléter |

## Scénarios exécutables PalotinLab

Les scénarios suivants sont définis dans `scenarios/executable/`. Ils utilisent le dataset isolé `recette` et les opérations actuellement exposées par l'adaptateur Palotin.

- `REC-LAB-001` : lecture de cellules numériques persistées (`read_cell`), smoke fonctionnel existant.
- `REC-LAB-002` : lecture de plusieurs cellules numériques (`read_cell`), valeurs et coordonnées de référence.
- `REC-LAB-003` : écriture numérique puis relecture (`write_cell`, `read_cell`), read-after-write dans l'environnement isolé.
- `REC-LAB-004` : écriture de zéro sur une cellule de base (`write_cell`, `read_cell`), vérification de la valeur numérique zéro et de l'absence de stockage (`exists: false`).
- `REC-LAB-005` : lecture d'une cellule consolidée (`read_aggregate`), consolidation sur Entite.
- `REC-LAB-006` : évaluation d'une pick list locale persistée (`evaluate_subset`), produits actifs.
- `REC-LAB-007` : évaluation d'une pick list globale persistée (`evaluate_subset`), produits de la famille Fruit.
- `REC-LAB-008` : deux écritures successives sur une cellule (`write_cell`, `read_cell`), seule la dernière valeur reste visible.
- `REC-LAB-009` : lecture d'une cellule valide mais absente (`read_cell`), zéro numérique et `exists: false`.
- `REC-LAB-010` : calcul de deux cellules de chiffre d'affaires par règle (`read_cell`), résultats exacts 105 et 13.
- `REC-LAB-011` : effacement par zéro puis nouvelle écriture non nulle (`write_cell`, `read_cell`), contrôle de la présence sparse avant et après.
- `REC-LAB-012` : écriture puis relecture d'un texte contenant ponctuation et saut de ligne (`write_cell`, `read_cell`), contrôle du type texte et de l'identité de la chaîne.
- `REC-LAB-013` : écriture sur coordonnée invalide via la route API réelle (`probe_invalid_write`), rejet et absence d'effet de bord sur une cellule témoin.
- `REC-LAB-014` : sauvegarde de définitions de pick lists locale et globale de même nom (`save_subset`, `evaluate_subset`), contrôle de l'isolation des portées.
- `REC-LAB-015` : modification runtime d'un attribut puis réévaluation d'une pick list filtrée (`write_attribute`, `evaluate_subset`), résultat actualisé.
- `REC-LAB-016` : lecture de cinq chemins en un appel `/cell/values` (`read_cells`), ordre, doublons, cellule calculée et cellule absente.
- `REC-SEC-004` : suite native `recette-standard`, avec assertions explicites sur les droits, comptes inactifs, invalidation de sessions, changement de mot de passe, restrictions de clés API et absence de secrets en clair dans le manifeste et le fichier de clés.

Ces scénarios valident le contrat fonctionnel de l'adaptateur en mémoire. Ils ne remplacent pas les recettes de durabilité après redémarrage, de transactions multi-cubes, de sécurité ou de persistance native, qui exigent des exécuteurs dédiés.

## Scénarios manuels

- REC-MAN-01 : complément Excel sur poste réel.
- REC-MAN-02 : vues, sélecteurs, Super TCD et menus contextuels.
- REC-MAN-03 : parcours visuel du Modeller.
- REC-MAN-04 : installation et désinstallation Windows.
- REC-MAN-05 : client Claude Desktop et serveur MCP local.
- REC-MAN-06 : vrais classeurs, sur copies expurgées.
- REC-MAN-07 : comparaison Palo 3.2 pour les seuls comportements de compatibilité conservés.

## Hors périmètre d'attendu strict

- Copy West → South (C12) : comportement exact à élucider.
- Fonctions/gestes Palo incertains : bloqués jusqu'à décision ou observation fiable.
- Optimisations différées : aucun critère tant qu'une décision ne les réactive pas.
