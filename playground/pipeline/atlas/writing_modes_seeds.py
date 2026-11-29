"""Synthetic French anchors and held-out minimal pairs; no private examples."""


def dimension(label, family, word, anchors, validation, stress=()):
    return dict(label=label, family=family, word=word, anchors=anchors, validation=validation, stress=stress)


DIMENSIONS = {
    "joy": dimension("Joy", "Emotion", "joie", [
        ("Le message est enfin arrivé et j'en ai souri toute la soirée.", "Le message est arrivé ce soir à dix-neuf heures."),
        ("Quel bonheur de retrouver les autres, j'avais envie de danser.", "J'ai retrouvé les autres dans la salle au premier étage."),
        ("En voyant mes graines germer, j'ai ri et voulu le raconter à tout le monde.", "Les premières tiges sont sorties du bac de semis."),
    ], [
        ("Le colis est arrivé et je jubile, l'attente en valait la peine !", "Le colis est arrivé et j'ai signé le bon de livraison."),
        ("Le public a applaudi et j'avais du mal à retenir mon sourire.", "Le public a applaudi à la fin de la représentation."),
        ("À l'annonce du résultat, j'ai bondi de joie.", "À l'annonce du résultat, j'ai éteint la radio."),
    ], [
        ("Je n'arrête pas de sourire depuis que j'ai lu la lettre.", "La lettre décrit sa joie ; moi, je ne suis pas joyeux."),
        ("Le week-end commence, je suis ravi !", "Le guide utilise le mot joie pour décrire le week-end.")
    ]),
    "sadness": dimension("Sadness", "Emotion", "tristesse", [
        ("En rentrant dans la maison vide, j'ai pleuré : ces voix me manquent.", "En rentrant dans la maison vide, j'ai fait le tour des pièces."),
        ("Le repas est terminé et je n'arrive pas à chasser la peine qui me tombe dessus.", "Le repas est terminé, il reste deux assiettes à laver."),
        ("Depuis la dernière répétition je suis abattu et rien ne me donne envie de rejouer.", "La dernière répétition a eu lieu au conservatoire."),
    ], [
        ("J'ai rangé son manteau avec un poids dans la poitrine, elle me manque.", "J'ai rangé son manteau sur le cintre en bois."),
        ("À la gare, j'avais les larmes aux yeux quand son train est parti.", "Son train est parti dès que les portes se sont fermées."),
        ("Depuis l'annulation du match, j'ai le cœur lourd.", "Le match a été annulé par l'organisateur."),
    ], [
        ("Le soir, le fauteuil vide me serre encore la gorge.", "Le texte décrit une tristesse liée au fauteuil vide ; je ne suis pas triste."),
        ("À la fermeture du café, j'avais envie de pleurer.", "L'article raconte la tristesse du patron à la fermeture du café.")
    ]),
    "anxiety": dimension("Anxiety", "Emotion", "anxiété", [
        ("Impossible de dormir : je redoute ce qu'ils vont me dire demain.", "Le rendez-vous de demain a été déplacé à neuf heures."),
        ("À chaque bruit du moteur, j'imagine qu'il va lâcher et ma poitrine se serre.", "J'ai noté l'heure des bruits du moteur pour le garage."),
        ("En attendant les résultats, je relis mon téléphone sans cesse et j'ai la boule au ventre.", "Les résultats seront disponibles sur le téléphone.")
    ], [
        ("Avant l'entretien je tourne en rond, persuadé que je vais tout oublier.", "Avant l'entretien j'ai relu la fiche de poste."),
        ("J'ai peur que le train soit annulé et que tout s'effondre derrière.", "Si le train est annulé, un car est prévu."),
        ("Depuis ce prélèvement j'imagine le pire et je n'arrive plus à me concentrer.", "Le résultat du prélèvement sera publié vendredi."),
    ], [
        ("La porte du cabinet s'ouvre et je sens mes mains trembler.", "Le patient raconte son anxiété devant la porte du cabinet ; je suis calme."),
        ("Trois fois j'ai vérifié l'itinéraire, j'ai peur de me perdre demain.", "Je n'ai aucune anxiété à l'idée de suivre l'itinéraire demain.")
    ]),
    "anger": dimension("Anger", "Emotion", "colère", [
        ("Ils ont encore changé le prix sans prévenir ; cette façon de faire me met hors de moi.", "Ils ont changé le prix hier et envoyé un nouveau devis."),
        ("J'ai serré les poings quand ils ont coupé la parole à mon amie.", "Ils ont pris la parole après mon amie."),
        ("Je fulmine : le voisin a recommencé malgré notre accord.", "Le voisin a commencé les travaux ce matin."),
    ], [
        ("Un troisième délai non annoncé, j'enrage à l'idée qu'ils recommencent.", "Ils ont annoncé un troisième délai de livraison."),
        ("Quand il a pris mon siège sans rien dire, j'ai senti monter la rage.", "Il s'est assis sur le siège près de la fenêtre."),
        ("Cette décision est injuste, j'en ai frappé la table.", "La décision a été communiquée à toute l'équipe."),
    ], [
        ("Lire sa réponse m'a donné envie de claquer la porte.", "Sa réponse explique sa colère. Je ne suis pas en colère."),
        ("Le portail est encore fermé, j'ai serré la mâchoire et juré.", "Il a raconté sa colère devant le portail fermé ; je l'ai écouté sans m'énerver.")
    ]),
    "introspection": dimension("Introspection", "Writing", "introspection", [
        ("Je me demande pourquoi je me tais dès que quelqu'un me demande mon avis.", "Quelqu'un m'a demandé mon avis pendant la réunion et je n'ai pas répondu."),
        ("Qu'est-ce que je cherche chaque fois que je retourne seul à la mer ?", "Je retourne seul à la mer chaque mois, le premier dimanche."),
        ("En relisant le message, je ne sais plus si je veux une réponse ou être rassuré.", "J'ai relu le message et vérifié si une réponse était arrivée."),
    ], [
        ("Pourquoi le silence du café me soulage-t-il autant quand je suis censé aimer la foule ?", "Le café était silencieux quand je me suis installé près de la vitrine."),
        ("Je crois que je refuse l'aide par peur de devoir quelque chose aux autres.", "J'ai refusé l'aide que les autres m'avaient proposée."),
        ("Je voulais gagner le match : est-ce le jeu qui m'intéressait, ou le regard des autres ?", "Je voulais gagner le match et nous avons perdu au dernier point."),
    ], [
        ("Au fond, qu'est-ce que je protège en gardant ce papier ?", "Le papier parle d'introspection et je l'ai rangé dans une enveloppe.")
    ]),
    "narration": dimension("Narration", "Writing", "narration", [
        ("Il a ouvert la fenêtre. Un chat a sauté dedans et nous avons couru derrière lui.", "La fenêtre permet aux animaux d'entrer dans la pièce."),
        ("Au milieu du concert le courant s'est coupé, puis le batteur a continué seul.", "Une coupure du courant peut interrompre le concert."),
        ("Au bout de la rue, Lina a trébuché. Je me suis retourné et l'ai rattrapée.", "Au bout de la rue le trottoir est irrégulier."),
    ], [
        ("Je montais dans le bus quand la porte s'est refermée ; le chauffeur m'a fait signe de remonter.", "La porte du bus se referme si le chauffeur ne la maintient pas ouverte."),
        ("À la piscine la lumière s'est éteinte ; quelqu'un a crié puis nous sommes tous ressortis.", "Les consignes de la piscine précisent la procédure en cas de panne de lumière."),
        ("Hier, j'ai réparé le loquet. Une vis est tombée, je l'ai retrouvée sous le banc.", "Le loquet est fixé au banc par une vis courte."),
    ]),
    "argumentation": dimension("Argumentation", "Writing", "argumentation", [
        ("On dit que la cour doit rester fermée pour la sécurité, mais cela déplace le risque vers la rue : il faut l'ouvrir sous surveillance.", "La cour est fermée pour la sécurité et donne sur la rue."),
        ("Je défends la gratuité du premier cours : elle n'élimine pas l'effort, elle permet de décider en connaissance de cause.", "Le premier cours est gratuit et l'inscription est payante."),
        ("L'objection au vote secret est recevable, mais le risque d'intimidation me paraît plus grave ; je choisirais le secret.", "Le vote se déroule à bulletin secret."),
    ], [
        ("Certes, déplacer le marché coûterait plus cher, mais l'accès en fauteuil s'améliorerait ; ce bénéfice justifie le coût.", "Le marché doit être déplacé vers une place plus accessible en fauteuil."),
        ("Limiter la vitesse gêne certains conducteurs ; cela ne suffit pas à écarter la mesure, car le risque concerne tous les piétons.", "La nouvelle limite de vitesse concerne cette route où circulent des piétons."),
        ("Je préfère prêter les livres plutôt que les vendre : à coût égal, ils profitent à davantage de personnes.", "La bibliothèque prête des livres, la librairie en vend."),
    ]),
    "planning": dimension("Planning", "Writing", "planification", [
        ("D'abord réserver la salle, puis prévenir le groupe ; je bloque jeudi pour préparer le matériel.", "La salle a été réservée, le groupe est prévenu et le matériel est prêt."),
        ("Pour finir le dossier cette semaine : prioriser les annexes le matin et prévoir une relecture vendredi.", "Les annexes du dossier ont été relues vendredi matin."),
        ("Je vais réparer le vélo demain : acheter une chambre à air avant de démonter la roue.", "J'ai réparé le vélo : j'ai démonté la roue et changé la chambre à air."),
    ], [
        ("Demain je peins la porte ; avant cela il faut acheter le rouleau, puis protéger les gonds.", "Hier j'ai peint la porte ; avant cela j'avais acheté le rouleau et protégé les gonds."),
        ("Cette semaine, appeler les deux fournisseurs lundi puis comparer les devis mardi.", "Cette semaine, j'ai appelé les deux fournisseurs lundi puis comparé les devis mardi."),
        ("Avant la sortie, vérifier l'itinéraire, distribuer les clés et prévoir un car si la météo change.", "Avant la sortie, l'itinéraire avait été vérifié, les clés distribuées et le car commandé."),
    ], [
        ("Mettre le four en route à dix-huit heures, ensuite sortir la pâte.", "Demain la boulangerie fermera à dix-huit heures ; je n'ai rien de prévu.")
    ]),
    "abstraction": dimension("Abstraction", "Cognition", "abstraction", [
        ("Cet échange illustre une distinction générale entre l'autorité d'un rôle et la confiance en une personne.", "Paul a demandé à la présidente de lui transmettre l'autorisation."),
        ("Un seuil n'est pas seulement une limite matérielle : il organise une différence entre dedans et dehors.", "Le seuil de la porte est haut de sept centimètres."),
        ("Ce cas suggère une règle : la répétition transforme un choix en institution collective.", "Ils ont répété le même choix trois fois dans le mois."),
    ], [
        ("L'attente dans la file met en lumière la différence entre l'ordre chronologique et la priorité reconnue.", "Dans la file, la personne arrivée deuxième est passée avant moi."),
        ("Ce cadeau illustre le glissement d'une relation de réciprocité vers une obligation permanente.", "Elle m'a offert un cadeau et je lui en ai offert un la semaine suivante."),
        ("Cette carte montre une tension entre représentation et territoire vécu.", "Cette carte indique trois chemins entre la gare et le village."),
    ]),
    "analysis": dimension("Analytical reasoning", "Cognition", "analyse", [
        ("Si la fuite continue vanne fermée, la fissure est en aval ; comparons les deux pressions pour le vérifier.", "La fuite continue et la vanne est fermée."),
        ("La différence entre les trajets s'explique soit par les arrêts, soit par le trafic ; je compare les mêmes horaires.", "Les deux trajets n'ont pas les mêmes arrêts ni les mêmes horaires."),
        ("La baisse peut venir d'un changement du public ou du prix ; isolons l'effet du prix à public comparable.", "Le prix a changé et le public aussi."),
    ], [
        ("Si la batterie tenait hier mais pas aujourd'hui, testons séparément le chargeur et le câble pour isoler la cause.", "La batterie a tenu hier mais pas aujourd'hui ; le chargeur et le câble sont sur la table."),
        ("Les deux salles ont des températures différentes ; en contrôlant l'exposition au soleil, on testera l'effet de l'isolation.", "Les deux salles ont des températures différentes et n'ont pas la même exposition au soleil."),
        ("Le coût a doublé alors que les heures n'ont pas changé, donc l'écart est dans le tarif ou les frais annexes.", "Le coût a doublé et les heures n'ont pas changé."),
    ]),
    "imagination": dimension("Imagination", "Cognition", "imagination", [
        ("Je rêve d'une bibliothèque où les livres poussent sur de grands arbres de papier.", "La bibliothèque possède des livres sur le papier et les arbres."),
        ("Et si les lumières du port étaient des étoiles tombées que des enfants recueillent ?", "Les lumières du port sont visibles quand les enfants rentrent."),
        ("J'invente un tableau dont les couleurs s'évadent la nuit pour repeindre la ville.", "Le tableau représente les couleurs de la ville la nuit."),
    ], [
        ("J'imagine un train qui ne s'arrêterait que dans les souvenirs de ses passagers.", "Le train ne s'arrête que dans les gares indiquées aux passagers."),
        ("J'invente une vallée où les échos deviennent des oiseaux au lever du jour.", "Dans la vallée on peut entendre l'écho et les oiseaux au lever du jour."),
        ("Si les gants parlaient, ils raconteraient les hivers oubliés au fond des tiroirs.", "Les gants d'hiver ont été oubliés au fond des tiroirs."),
    ]),
    "anticipation": dimension("Anticipation", "Time", "anticipation", [
        ("Je me demande à quoi ressemblera la rue lorsque les arbres auront poussé.", "Je me rappelle la rue avant que les arbres ne poussent."),
        ("J'attends le premier jour de cours : comment les nouveaux se sentiront-ils en arrivant ?", "Je me souviens du premier jour de cours et de l'arrivée des nouveaux."),
        ("Je projette déjà ce que nous pourrions entendre quand les travaux du tunnel seront terminés.", "Je repense aux bruits des travaux du tunnel avant leur fin."),
    ], [
        ("J'essaie d'imaginer comment nous nous sentirons après l'ouverture de la galerie.", "Je repense à ce que nous avons ressenti après l'ouverture de la galerie."),
        ("Je me demande quelle sera la couleur du ciel demain à la fin de la randonnée.", "Je me souviens de la couleur du ciel hier à la fin de la randonnée."),
        ("Je vois presque le moment où le jardin sera rempli à nouveau au printemps prochain.", "Je revois le jardin plein au printemps dernier."),
    ]),
    "recollection": dimension("Recollection", "Time", "souvenir", [
        ("Je revois le car qui nous déposait devant l'école et son odeur de laine mouillée.", "Le car me dépose devant l'école tous les matins."),
        ("En pensant à l'ancienne cuisine, je retrouve le bruit de la cafetière du dimanche.", "Le bruit de la cafetière retentit dans la cuisine."),
        ("Ce ticket me ramène à l'été où j'ai pris le bateau pour la première fois.", "Le ticket indique l'heure de départ du bateau cet été."),
    ], [
        ("La lumière du stade me ramène au premier match où mon père m'avait emmené.", "La lumière du stade sera allumée pour le prochain match."),
        ("Je retrouve l'odeur de la peinture de la chambre, telle qu'elle était il y a dix ans.", "Je me demande quelle odeur aura la peinture de la chambre après les travaux."),
        ("Je me rappelle nos soirées au piano, jusque dans la façon dont la pédale grinçait.", "La pédale grince quand le piano est joué ce soir."),
    ]),
}

# A mixed text should score above each single-mode control on the mode it adds.
MIXED_CASES = [
    ("planning", "introspection",
     "Pour le prochain concert, je vais réserver la salle lundi et préparer les partitions mardi.",
     "Je me demande pourquoi j'ai autant besoin de tout contrôler avant le concert."),
    ("recollection", "joy",
     "Je me rappelle la nappe bleue et le bruit des couverts au dernier repas à la montagne.",
     "Penser à ce repas me fait rire de bonheur, j'ai envie de revoir tout le monde."),
    ("narration", "analysis",
     "Le chauffage s'est arrêté ; j'ai ouvert le boîtier, puis il a redémarré quand j'ai bougé le câble.",
     "Le câble pourrait être mal fixé : testons sa continuité et l'alimentation séparément pour isoler la panne."),
    ("anticipation", "anxiety",
     "J'essaie d'imaginer les premiers clients autour des tables quand le nouveau café ouvrira demain.",
     "Je tourne en rond et mes mains transpirent, j'ai peur de faire une erreur avec la caisse du café."),
]
