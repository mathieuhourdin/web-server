"""Synthetic French pairs for the eight active writing dimensions, round 4.

No private text. 16 build pairs and 6 validation pairs per dimension, mixing
short, long, list and a few implicit pairs. What changed from the served pairs:
the neutral side keeps the subject but rotates through several ways of writing
about it (the bare fact, an analysis, an open question, a short plan, the
decided version, another non-opposite feeling...), so the axis keeps only the
quality instead of "personal and charged writing versus a dry fact".

Per dimension, the contrasts used:
  emotional_load   distress vs fact / calm analysis / mild other feeling / plan
  contentment      satisfaction vs fact / analysis / neutral interest / plan
  insight          new understanding vs fact / open question / bare feeling / plan
  doubt            hesitation vs the decided version / fact / plan / settled view
  accomplishment   done or progressing vs planned / stalled / described / mulled over
  future           long-term projection vs present / short to-do / past / reflection
  past             memory vs today's log / present / plan / general remark
  narrative        events in sequence (A) vs reflection or notes on them (B)
"""

from pair_variety_seeds import PAIRS as VARIETY

PAIRS = {
    "emotional_load": {"build": [
        ("En rentrant dans l'appart vide j'ai pleuré, elle me manque tellement.", "En rentrant dans l'appart vide j'ai ouvert les fenêtres et rangé les courses."),
        ("Je suis terrifié à l'idée de rater la soutenance, j'en dors plus.", "La soutenance approche, je me dis que c'est surtout un exercice de clarté."),
        ("Il a encore annulé au dernier moment, je suis furieux, j'ai envie de tout envoyer balader.", "Il a encore annulé au dernier moment, ça me fait sourire, c'est tellement lui."),
        ("Mon genou me fait mal depuis trois jours et ça m'angoisse, j'imagine le pire.", "Mon genou me fait mal depuis trois jours, je prends rendez-vous chez le kiné jeudi."),
        ("Je suis submergé, tout s'accumule et j'ai l'impression de couler.", "Beaucoup de choses s'accumulent cette semaine : trois rendus et un déménagement."),
        ("Le message de mon père m'a mis dans une colère noire, il me rabaisse toujours.", "Le message de mon père montre qu'il a du mal à comprendre mes choix d'études."),
        ("Depuis l'enterrement j'ai le cœur lourd, tout me paraît gris.", "Depuis l'enterrement, je découvre plein de choses sur sa jeunesse en lisant ses lettres."),
        ("J'ai peur de ne jamais trouver de boulot, l'argent fond et je panique.", "Je cherche un boulot : cette semaine j'envoie cinq candidatures et je relance deux contacts."),
        ("Journée bizarre. Le matin j'ai bossé sur le mémoire à la bibli, puis déjeuner rapide. En fin d'après-midi, coup de fil de ma sœur : maman a fait un malaise et elle est à l'hôpital. Depuis j'ai la boule au ventre, je n'arrive à penser à rien d'autre, j'ai pleuré dans le métro. J'ai peur de ce que les médecins vont dire demain.",
         "Journée bizarre. Le matin j'ai bossé sur le mémoire à la bibli, puis déjeuner rapide. En fin d'après-midi, coup de fil de ma sœur : maman passe des examens à l'hôpital demain, c'est prévu depuis un moment. On a organisé qui l'accompagne, j'ai pris le métro pour rentrer et j'ai préparé à manger. Les résultats arriveront dans la semaine."),
        ("Réunion avec l'équipe ce matin. Le chef a présenté mon travail comme si c'était le sien, devant tout le monde. J'ai serré les dents mais je bouillais, j'avais envie de hurler. Toute la journée j'ai ruminé, je me suis senti humilié et impuissant. Ce soir encore j'ai le ventre noué rien que d'y penser.",
         "Réunion avec l'équipe ce matin. Le chef a présenté le travail commun sans détailler qui avait fait quoi. Ça m'a fait réfléchir à la façon dont on rend visible le travail de chacun dans une équipe, et à ce que je pourrais proposer : un tableau des contributions, peut-être. Je vais en parler à la prochaine rétro."),
        ("Week-end chez mes parents. Dès le premier repas mon père a commencé à critiquer ma façon de vivre, et je me suis senti redevenir un ado. J'ai fini par m'énerver, porte claquée, et je suis resté dans ma chambre à me sentir minable et triste. Le dimanche j'avais juste envie de fuir.",
         "Week-end chez mes parents. Dès le premier repas mon père a sorti ses vieilles photos de voyage et on a passé la soirée à les commenter. Je suis monté dans mon ancienne chambre retrouver mes posters d'ado. Le dimanche on a fait une longue balade en forêt."),
        ("Je n'en peux plus de ce chantier. Les ouvriers ont encore pris du retard, le devis a doublé et personne ne répond au téléphone. Je suis à bout, je dors mal, je me réveille à 4h en pensant à l'argent. J'ai l'impression que ça ne finira jamais.",
         "Point sur le chantier. Les ouvriers ont pris du retard et le devis a été revu. Plan : appeler le chef de chantier lundi, demander un calendrier écrit, comparer avec un deuxième devis avant de signer quoi que ce soit. Je fixe une limite de budget et je m'y tiens."),
        ("- angoisse depuis ce matin\n- rendu de vendredi pas prêt\n- je panique, je n'y arriverai pas", "- rendu de vendredi\n- relire la partie 2\n- envoyer à Paul jeudi"),
        ("Ce qui me pèse :\n- la dispute avec Léa\n- la solitude le soir\n- l'impression de tout rater", "Ce que je note :\n- la discussion avec Léa\n- les soirées à la maison\n- le rythme de la semaine"),
        ("J'ai relu son message vingt fois et je n'ai pas réussi à manger de la journée.", "J'ai relu son message et je lui ai répondu après le déjeuner."),
        ("Je me suis enfermé dans la salle de bain pour que personne ne m'entende.", "Je me suis enfermé dans la salle de bain pour peindre les plinthes au calme."),
    ], "validation": [
        ("Je suis tellement en colère contre moi-même, j'ai tout gâché.", "Je fais le bilan : certaines choses ont marché, d'autres moins."),
        ("La nuit je tourne en rond, persuadé que tout va s'écrouler.", "La nuit je dors bien depuis que j'ai repris le sport."),
        ("Son départ me brise, je n'arrive pas à arrêter de pleurer.", "Son départ est prévu en mars, on organise une petite fête."),
        ("Encore une remarque humiliante en réunion, je bous de rage.", "Encore une remarque en réunion sur le planning, on ajuste."),
        ("- stress énorme\n- peur du rendez-vous\n- envie de tout annuler", "- rendez-vous à 10h\n- apporter les papiers\n- prendre le bus 38"),
        ("Ça me ronge de ne pas savoir comment il va, je vérifie mon téléphone toutes les cinq minutes.", "Je ne sais pas comment il va, je l'appellerai ce week-end."),
    ]},
    "contentment": {"build": [
        ("Super soirée au bar avec les copains, ça m'a fait un bien fou.", "Soirée au bar avec les copains, on est rentrés vers une heure."),
        ("Je suis vraiment content de ma journée, j'ai fait tout ce que je voulais.", "J'ai fait tout ce que j'avais prévu aujourd'hui, case par case."),
        ("Dîner trop bon chez Inès, je me suis régalé, quel bonheur.", "Dîner chez Inès, j'étais curieux de goûter sa recette éthiopienne."),
        ("Quelle chance d'avoir des amis pareils, je me sens tellement entouré.", "Il faudrait que j'organise un dîner avec mes amis le mois prochain."),
        ("J'adore ces matins tranquilles au café, je savoure chaque minute.", "Le matin je prends un café au comptoir avant d'aller bosser."),
        ("La balade en vélo au bord de l'eau était délicieuse, j'étais heureux.", "La balade en vélo au bord de l'eau fait 40 km, le parcours est plat et bien balisé."),
        ("Ravi de mon nouveau vélo, je n'arrête pas de le regarder.", "J'ai reçu mon nouveau vélo, il faudra régler la selle."),
        ("Trop content : mon vieux chien remarche, il dort à mes pieds en soupirant d'aise.", "Le chien dort à mes pieds depuis une heure."),
        ("Dimanche parfait. Grasse mat, puis marché avec Zoé, on a acheté des fraises et du fromage. L'après-midi on a lu au parc au soleil, j'avais l'impression que le temps s'arrêtait. Le soir petit dîner sur le balcon. Je me sens tellement bien, reconnaissant pour ces moments simples.",
         "Dimanche. Grasse mat, puis marché avec Zoé, on a acheté des fraises et du fromage. L'après-midi on a lu au parc, il faisait vingt-deux degrés. Le soir petit dîner sur le balcon, puis j'ai préparé mon sac pour lundi et vérifié l'heure du train."),
        ("Gros rendu de projet aujourd'hui. On a présenté au client, et ça s'est super bien passé. Franchement je suis fier et heureux, ça faisait des semaines qu'on bossait dessus, et voir leurs têtes contentes m'a fait un bien fou. J'ai fêté ça avec l'équipe autour d'un verre, quelle belle journée.",
         "Gros rendu de projet aujourd'hui. On a présenté au client, la réunion a duré deux heures. Je me dis qu'on aurait pu mieux répartir la présentation entre nous, et que les questions sur le budget méritaient une slide dédiée. On fera un retour d'expérience avec l'équipe la semaine prochaine."),
        ("Retrouvailles avec Bastien après six mois. On a marché tout l'après-midi dans Paris en parlant de tout, j'avais oublié à quel point on rigole ensemble. Je suis rentré le cœur léger, plein de gratitude pour cette amitié.",
         "Retrouvailles avec Bastien après six mois. On a marché tout l'après-midi dans Paris, il m'a expliqué son nouveau travail dans l'énergie, très technique, je posais plein de questions. Je suis rentré en métro en relisant mes notes sur le sujet."),
        ("Les vacances à la mer se terminent. Tous les jours baignade, sieste, glaces, parties de cartes le soir. J'ai adoré chaque moment, je me sens reposé et vraiment heureux, ça faisait longtemps.",
         "Les vacances à la mer se terminent. Demain il faudra ranger la maison, rendre les clés à neuf heures et prendre la route avant les bouchons. À la rentrée je dois reprendre le dossier de financement et voir le dentiste."),
        ("Bilan de la semaine :\n- super soirée chez Yanis\n- footing au soleil, génial\n- je suis content", "Semaine :\n- soirée chez Yanis\n- footing mardi\n- courses samedi"),
        ("Trucs qui m'ont rendu heureux :\n- le concert\n- l'appel de mamie\n- le pain chaud ce matin", "Trucs à faire :\n- réserver le concert\n- appeler mamie\n- acheter du pain"),
        ("Je suis rentré en sifflotant, avec l'envie de serrer tout le monde dans mes bras.", "Je suis rentré en bus et j'ai salué le gardien."),
        ("J'ai fait durer le café en terrasse une heure de plus, juste pour profiter de la lumière.", "J'ai pris un café en terrasse en attendant l'ouverture de la poste."),
    ], "validation": [
        ("Quelle belle journée, je me sens comblé.", "Journée ordinaire, rien de particulier à signaler."),
        ("Merci la vie pour ce week-end au calme, je me suis régalé.", "Le week-end au calme m'a permis d'avancer sur le rangement."),
        ("Trop heureux de voir que des gens écoutent mon podcast !", "Des gens écoutent mon podcast, il faudra regarder les statistiques."),
        ("Le repas de famille était génial, j'ai adoré revoir tout le monde.", "Le repas de famille réunissait une vingtaine de personnes."),
        ("- soleil\n- bonne bouffe\n- je suis bien", "- soleil\n- bonne bouffe\n- rendez-vous à 15h"),
        ("Je savoure : le mémoire est rendu et j'ai enfin du temps pour moi.", "Le mémoire est rendu ; prochaine étape, préparer la soutenance."),
    ]},
    "insight": {"build": [
        ("Je comprends enfin que j'évite les conflits parce que j'ai peur d'être rejeté.", "J'évite souvent les conflits avec mes collègues."),
        ("Je réalise que si je procrastine, c'est parce que j'ai peur que le résultat soit mauvais.", "Pourquoi est-ce que je procrastine autant ? Je ne sais pas."),
        ("En fait ma colère contre lui venait surtout de ma propre fatigue.", "Je suis en colère contre lui et très fatigué."),
        ("Ce que je comprends aujourd'hui, c'est que je dors mieux quand je coupe les écrans tôt.", "Aujourd'hui je vais couper les écrans à vingt et une heures."),
        ("Je me rends compte que je remets toujours à plus tard ce qui me fait peur.", "J'ai remis à plus tard l'appel au plombier."),
        ("Tout s'éclaire : je m'ennuie au travail parce que je n'apprends plus rien.", "Je m'ennuie au travail ; est-ce le poste, l'équipe, moi ? Aucune idée."),
        ("J'ai compris que ce n'était pas la ville qui me pesait, mais le rythme que je m'impose.", "La ville me pèse, je me sens oppressé dans le métro."),
        ("Je vois maintenant que le problème de l'organisation venait de deux rôles mélangés.", "Je dois revoir l'organisation : séparer les deux rôles la semaine prochaine."),
        ("Longue balade seul en forêt. Au bout d'une heure de marche, quelque chose s'est dénoué : j'ai compris que si je remplis tous mes week-ends, c'est pour ne pas me retrouver face à la question de ce que je veux vraiment. Le vide me fait peur, alors je l'évite. Ça me paraît évident maintenant, et ça change ma façon de voir mes semaines.",
         "Longue balade seul en forêt. Au bout d'une heure de marche je suis arrivé à l'étang, j'ai mangé mon sandwich sur un tronc et regardé les canards. Mes week-ends sont souvent très remplis, celui-là était plus calme. Retour en fin d'après-midi par le chemin des crêtes."),
        ("Discussion avec Margaux hier soir. En l'écoutant parler de son frère, j'ai réalisé que je reproduis exactement la même chose avec ma sœur : je joue le rôle de celui qui sait, pour ne pas montrer que j'ai besoin d'elle. Ça m'a frappé d'un coup. Je comprends mieux nos disputes maintenant.",
         "Discussion avec Margaux hier soir. Elle m'a parlé de son frère, de leurs disputes, et ça m'a fait penser à ma sœur. Est-ce qu'on se ressemble, elle et moi, dans nos familles ? Je ne sais pas trop. On a continué à discuter jusqu'à minuit sans vraiment conclure."),
        ("Encore une journée où j'ai tourné en rond sur le mémoire. Mais ce soir, en relisant mes notes, j'ai compris d'où venait le blocage : j'essaie d'écrire la théorie avant d'avoir clarifié le terrain. C'est l'ordre qui est faux, pas moi. Ça me soulage de le voir aussi clairement.",
         "Encore une journée où j'ai tourné en rond sur le mémoire. Ce soir, en relisant mes notes, je me suis senti découragé et un peu perdu, avec l'impression d'avoir trop de pistes. J'ai fermé l'ordinateur et je suis allé courir pour me changer les idées."),
        ("Rendez-vous avec mon encadrant. En l'entendant reformuler mon projet, j'ai saisi que mon vrai sujet n'est pas l'histoire des jardins ouvriers, mais la manière dont les habitants s'approprient un lieu. Tout le reste s'organise autour de ça. C'est une vraie découverte pour moi.",
         "Rendez-vous avec mon encadrant. Il m'a demandé de reformuler mon projet et de lui envoyer un plan détaillé d'ici trois semaines. Prochaines étapes : finir les entretiens, ficher deux livres, rédiger l'introduction. Je bloque mes matinées pour ça."),
        ("Ce que j'ai compris cette semaine :\n- je dis oui pour être aimé\n- la fatigue me rend injuste\n- j'ai besoin de solitude pour créer", "Ce qui s'est passé cette semaine :\n- j'ai dit oui à trois projets\n- j'étais fatigué\n- j'ai passé du temps seul"),
        ("Leçons du chantier :\n- commander les matériaux tôt\n- les retards viennent de ma peur de trancher", "Notes du chantier :\n- livraison prévue en juin\n- matériaux à commander"),
        ("D'un coup, tout ce qui m'arrivait ces derniers mois a pris sens.", "Ces derniers mois, il m'est arrivé beaucoup de choses."),
        ("Le déclic est venu en relisant mon journal de l'an dernier : je refais les mêmes choix.", "En relisant mon journal de l'an dernier, j'ai retrouvé les mêmes lieux de vacances."),
    ], "validation": [
        ("Je réalise que j'ai peur de réussir, pas d'échouer.", "J'ai peur de l'examen de lundi."),
        ("C'est en rangeant le grenier que j'ai compris pourquoi je garde tout : j'ai peur d'oublier.", "J'ai rangé le grenier et gardé les cartons de photos."),
        ("En fait, ce qui me fatigue dans ces réunions, c'est de devoir jouer un rôle.", "Ces réunions me fatiguent ; je ne sais pas vraiment pourquoi."),
        ("Je comprends maintenant pourquoi le planning de l'équipe était si compliqué : je voulais tout prévoir.", "Le planning de l'équipe est compliqué, il faudra le simplifier."),
        ("- compris : je fuis les conflits\n- compris : je m'épuise à plaire", "- conflit avec Paul\n- soirée épuisante"),
        ("D'un coup j'ai saisi que ce projet ne me plaisait plus depuis des mois.", "Le projet a été présenté à l'équipe en mai."),
    ]},
    "doubt": {"build": [
        ("Je ne sais pas si je dois accepter ce poste, je change d'avis toutes les heures.", "J'accepte ce poste, ma décision est prise."),
        ("Est-ce que je suis vraiment fait pour l'enseignement ? Je n'en suis plus sûr.", "J'enseigne depuis deux ans, au collège du quartier."),
        ("J'hésite encore entre partir jeudi ou vendredi, les deux ont des avantages.", "Je pars vendredi : train de 8h, arrivée à midi."),
        ("Peut-être que je me suis trompé sur toute la ligne avec ce projet.", "Ce projet m'a appris à mieux découper mon travail."),
        ("Je ne sais plus quoi penser de notre relation, je suis perdu.", "Je sais ce que je veux dans notre relation et je lui ai dit."),
        ("Je doute du plan de mon roman, rien ne me semble tenir.", "Le plan de mon roman compte trois parties et douze chapitres."),
        ("Aller au rassemblement ou pas ? Je n'arrive pas à trancher.", "Demain je vais au rassemblement avec Romane, départ à 14h."),
        ("Je me demande si j'ai bien fait de quitter Paris.", "Quitter Paris m'a permis de retrouver un rythme plus calme."),
        ("Grosse question depuis une semaine : est-ce que je reprends un CDI ou est-ce que je continue en freelance ? D'un côté la sécurité, de l'autre la liberté. Chaque fois que je penche d'un côté, je trouve une raison de revenir en arrière. J'ai fait des listes, demandé conseil, et je ne suis toujours pas plus avancé. Je ne sais vraiment pas.",
         "Grosse question tranchée cette semaine : je reprends un CDI. J'ai comparé la sécurité et la liberté, fait des listes et demandé conseil, et le CDI l'emporte nettement pour les deux prochaines années. J'ai signé lundi, je commence le premier du mois. Ça clarifie beaucoup de choses."),
        ("Le comité a rendu son avis sur l'article. Ils demandent de grosses révisions. Je relis mon texte et je ne sais plus s'il vaut quelque chose : peut-être que l'argument central ne tient pas, peut-être que je n'ai pas le niveau. Faut-il tout réécrire, ou abandonner et passer à autre chose ? Je doute de tout.",
         "Le comité a rendu son avis sur l'article. Ils demandent des révisions sur la méthode et la bibliographie, avec trois remarques détaillées. Le délai est de deux mois. J'ai classé les remarques par ordre d'importance et prévu de reprendre la section deux en premier."),
        ("Déménagement dans dix jours et toujours rien de décidé. Je garde le canapé ou pas ? Je loue un camion ou je paie des déménageurs ? Est-ce que je pars un samedi ou en semaine ? À chaque option je trouve un inconvénient, et ça me prend la tête. Je sais pas, vraiment je sais pas.",
         "Déménagement dans dix jours. Programme : je vends le canapé, je loue un camion pour le samedi, et mes frères viennent aider. Les cartons sont commandés. Il reste juste à prévenir la banque."),
        ("Ce soir, à la terrasse, Bastien m'a demandé si j'étais heureux dans ce que je fais. Je n'ai pas su répondre. Est-ce que ce travail a du sens ? Est-ce que je reste par confort ? Je n'arrive pas à démêler ce que je veux vraiment de ce que je crois devoir vouloir.",
         "Ce soir, à la terrasse, Bastien m'a demandé si j'étais heureux dans ce que je fais. Je lui ai expliqué ce qui me plaît dans ce travail : l'autonomie, les gens, le fait d'apprendre. On a parlé de son nouveau poste, puis on a commandé une deuxième tournée."),
        ("Options :\n- rester ? partir ?\n- aucune idée\n- je change d'avis tous les jours", "Décision :\n- je reste\n- je préviens l'équipe lundi\n- je pose mes congés"),
        ("Questions :\n- est-ce le bon moment ?\n- est-ce que j'en ai envie ?\n- et si je me trompe ?", "Points :\n- c'est le bon moment\n- j'en ai envie\n- le budget est prêt"),
        ("J'ai écrit le mail de démission, puis je l'ai mis en brouillon, puis je l'ai supprimé.", "J'ai écrit le mail de démission et je l'ai envoyé à 9h."),
        ("Devant le rayon, j'ai pris le pull, je l'ai reposé, repris, et je suis reparti sans rien.", "Devant le rayon, j'ai pris le pull bleu et je suis passé en caisse."),
    ], "validation": [
        ("Je ne suis pas certain que ce déménagement soit une bonne idée.", "Le déménagement est prévu pour le mois d'août."),
        ("J'hésite encore : rester ou partir, je change d'avis chaque heure.", "J'ai décidé de rester, c'est réglé."),
        ("Est-ce que je fais fausse route avec cette appli ? Je ne sais pas.", "L'appli compte maintenant cent utilisateurs."),
        ("Peut-être que je me trompe sur elle, je n'arrive pas à trancher.", "Je l'ai rencontrée au mariage de Paul."),
        ("- CDI ou freelance ??\n- je ne sais pas", "- CDI signé\n- début le 1er"),
        ("Je ne sais pas si je dois l'appeler ou attendre qu'il le fasse.", "Je l'appelle demain soir après le travail."),
    ]},
    "accomplishment": {"build": [
        ("J'ai fini le chapitre deux du mémoire et je l'ai envoyé à ma directrice.", "Je dois finir le chapitre deux du mémoire et l'envoyer à ma directrice."),
        ("Aujourd'hui j'ai codé la connexion de l'appli, elle marche.", "Aujourd'hui je regarde comment coder la connexion de l'appli."),
        ("J'ai réparé la machine à laver : joint et filtre changés.", "La machine à laver a un problème de joint et de filtre."),
        ("Nettoyage du code terminé, trois modules supprimés.", "Le code contient trois modules qu'on pourrait supprimer."),
        ("Couru 15 km ce matin.", "Je voudrais courir 15 km d'ici l'été."),
        ("J'ai repeint l'entrée et monté l'étagère.", "Il faut repeindre l'entrée et monter l'étagère."),
        ("Candidature envoyée, dossier complet.", "La candidature demande un CV, une lettre et deux recommandations."),
        ("J'ai tenu ma décision : un mois sans alcool.", "Je réfléchis à faire un mois sans alcool."),
        ("Ce matin j'ai bouclé la migration de la base et déployé en prod. L'après-midi j'ai écrit les tests manquants et corrigé les deux bugs signalés par les utilisateurs. Le soir j'ai relu la partie théorique du mémoire. Tout ce qui était sur la liste est fait.",
         "Journée de préparation. Le matin il faudra boucler la migration de la base avant de déployer en prod. L'après-midi je compte écrire les tests manquants et regarder les deux bugs signalés par les utilisateurs. Si j'ai le temps, relire la partie théorique du mémoire. La liste est longue."),
        ("Cette semaine sur le questionnaire de l'enquête : j'ai rédigé les vingt questions, fait deux passations tests et ajusté l'ordre des thèmes. J'ai aussi fini de résumer le rapport annuel.",
         "Cette semaine, le questionnaire de l'enquête : il faudra rédiger une vingtaine de questions, prévoir deux passations tests et réfléchir à l'ordre des thèmes. Le rapport annuel est aussi à résumer."),
        ("Sortie vélo de 150 km aujourd'hui. Départ à 7h, deux côtes passées, arrivée à Tours à 18h. J'ai tenu le rythme jusqu'au bout.",
         "Le parcours vélo jusqu'à Tours fait 150 km. Départ prévu à 7h, deux côtes au programme, arrivée vers 18h si le rythme tient. Il faudra emporter assez d'eau et de quoi réparer une crevaison."),
        ("Bilan du mois : le site de l'asso est en ligne, quarante adhérents s'y sont inscrits, j'ai livré le formulaire de don et la newsletter. J'ai aussi rendu mon dossier de formation et il est validé.",
         "Réflexion du mois : je me demande quelle place donner au site de l'asso par rapport à ma formation. Le formulaire de don et la newsletter posent des questions de conception, et la formation demande encore beaucoup de travail. Il faudrait que je clarifie mes priorités."),
        ("Fait aujourd'hui :\n- ✔ migration\n- ✔ tests\n- ✔ mail à ma directrice", "À faire aujourd'hui :\n- migration\n- tests\n- mail à ma directrice"),
        ("Avancées :\n- imprimante réparée\n- factures envoyées\n- sauvegarde réglée", "Chantiers :\n- imprimante\n- factures\n- sauvegarde"),
        ("La pile de copies corrigées est sur le bureau, la dernière tout en haut.", "La pile de copies à corriger est sur le bureau."),
        ("Le site affiche maintenant la nouvelle page, et les premiers messages arrivent.", "Le site affiche l'ancienne page ; la nouvelle est en maquette."),
    ], "validation": [
        ("J'ai rendu le dossier, et il est bien noté.", "Le dossier est à rendre dans dix jours."),
        ("Refacto terminé, le paiement passe par un module séparé.", "Le refacto du paiement reste à faire."),
        ("J'ai enfin appelé le notaire et tout est réglé.", "Il faudrait que j'appelle le notaire."),
        ("- portail réparé ✔\n- haie taillée ✔", "- portail à réparer\n- haie à tailler"),
        ("Fini le semi-marathon en 1h52 !", "Le semi-marathon a lieu dimanche."),
        ("Cette semaine j'ai bouclé trois chapitres.", "Cette semaine je dois boucler trois chapitres."),
    ]},
    "future": {"build": [
        ("Dans quelques années j'aimerais vivre à la campagne avec un atelier.", "Je vis en ville dans un deux-pièces sans atelier."),
        ("Un jour je ferai le tour de l'Amérique du Sud à vélo.", "L'été dernier j'ai fait le tour de la Bretagne en train."),
        ("J'imagine déjà le podcast écouté par des milliers de gens.", "Au début, le podcast n'avait que trois auditeurs : moi, Elsa et Victor."),
        ("Plus tard, je me vois enseigner et transmettre ce que j'ai appris.", "J'aime transmettre ce que j'apprends, ça m'aide à comprendre."),
        ("J'espère qu'à la rentrée je serai sorti de cette période difficile.", "En ce moment c'est une période difficile."),
        ("Mon rêve : que cette association devienne un jour mon vrai métier.", "Je m'occupe de cette association le soir, en plus de mon travail."),
        ("L'an prochain, si tout va bien, on aura peut-être un enfant.", "L'an dernier, on a gardé les enfants de ma sœur tout l'été."),
        ("D'ici cinq ans je veux avoir monté ma propre boîte.", "Monter une boîte demande beaucoup d'énergie et de courage."),
        ("Je pense beaucoup à l'après-formation. J'aimerais prendre six mois pour voyager, peut-être en Amérique latine, puis revenir pour lancer vraiment mon atelier de céramique. J'imagine une petite équipe, des clients fidèles, une boutique sur une place. Dans dix ans, je voudrais que ce soit un vrai lieu de rencontre pour le quartier.",
         "Je pense beaucoup à ma formation en ce moment. J'apprends le tournage, je prépare l'examen de fin d'année, et le reste du temps je vends quelques pièces au marché à des clients fidèles. Je travaille surtout dans l'atelier partagé du quartier."),
        ("Avec Elsa on parle souvent de notre vie future. On s'imagine dans une maison avec un jardin, des chats, des amis qui passent le week-end. Peut-être à Marseille, peut-être à la montagne. J'ai hâte de voir ce que ça donnera, j'espère qu'on y arrivera d'ici quelques années.",
         "Avec Elsa on vit dans un petit appartement à Paris. On a deux chats, des amis passent souvent le week-end, et on fait les courses au marché du dimanche. Elsa travaille à la mairie, moi je bosse depuis la maison la plupart du temps."),
        ("Je me projette dans la carrière que j'aimerais avoir : d'abord quelques années comme cuisinier pour apprendre, puis mon propre restaurant, puis peut-être enseigner. Je m'imagine à cinquante ans, avec un livre de recettes publié et des apprentis que j'aide à trouver leur voie.",
         "Je repense à mon parcours : d'abord quelques années comme serveur, puis l'école hôtelière, puis le premier poste en cuisine. À vingt ans, je ne savais pas du tout où j'allais, j'ai changé trois fois d'orientation."),
        ("Quand la plateforme sera stable, je voudrais ouvrir aux amis, puis aux amis d'amis, puis faire une vraie version mobile. À terme, j'aimerais qu'on puisse y écrire à plusieurs, partager des carnets de voyage, et que ça devienne un réseau d'écriture intime.",
         "La plateforme aujourd'hui, c'est un outil d'écriture que j'utilise surtout seul, avec quelques amis. Ce qui me plaît, c'est l'écriture intime sans pression de publication. Ce qui me pose question, c'est le partage : qui voit quoi, et comment le rendre lisible."),
        ("Demain je commence le chapitre trois, puis j'appelle ma directrice pour caler un rendez-vous.", "Hier j'ai commencé le chapitre trois, puis j'ai appelé ma directrice pour caler un rendez-vous."),
        ("Rêves :\n- tour du monde en voilier\n- une maison avec atelier\n- une équipe pour la boutique", "En ce moment :\n- voile le week-end\n- un petit appart\n- la boutique en solo"),
        ("Ce week-end j'irai enfin voir l'expo, puis dîner chez Yanis.", "Le week-end dernier je suis allé voir l'expo, puis dîner chez Yanis."),
        ("J'ai ouvert un carnet « La boutique dans 10 ans » et je l'ai rempli en une soirée.", "J'ai ouvert le carnet des commandes de la boutique et j'en ai traité deux."),
    ], "validation": [
        ("J'espère que d'ici l'été je serai enfin sorti de cette période.", "Cet été je suis sorti tous les soirs."),
        ("Quand j'aurai fini la thèse, je voudrais prendre six mois pour voyager.", "J'ai fini le chapitre trois de la thèse."),
        ("Je rêve du jour où on vivra tous ensemble dans une grande maison.", "On vit à quatre dans une colocation."),
        ("À terme j'aimerais que cette association devienne mon vrai métier.", "La réunion de l'association a eu lieu hier."),
        ("- dans 10 ans : une famille, un jardin, des livres", "- en ce moment : coloc, mémoire, vélo"),
        ("Plus tard, j'aimerais revenir vivre près de mes parents.", "Mes parents habitent à vingt minutes de chez moi."),
    ]},
    "past": {"build": [
        ("Ça me rappelle les étés chez ma grand-mère, quand on mangeait des figues sous l'arbre.", "Ce midi j'ai mangé des figues sous l'arbre du jardin."),
        ("Quand j'avais quinze ans, je rêvais déjà de vivre au bord de la mer.", "Je vis au bord de la mer pour le travail."),
        ("Je repense à nos années de fac, tout semblait possible à l'époque.", "Ce matin j'étais à la fac, cours de 9h à midi."),
        ("Il y a dix ans, à la même période, je venais d'arriver à Paris sans connaître personne.", "Dans dix jours j'arrive à Marseille, je ne connais personne là-bas."),
        ("Mon père m'emmenait pêcher le dimanche, je revois encore sa vieille casquette.", "Dimanche je suis allé pêcher avec mon père, on a pris deux truites."),
        ("Je me souviens de mon premier jour de travail, j'avais tellement peur.", "Le premier jour de travail est souvent intimidant pour tout le monde."),
        ("À l'époque du lycée, je passais mes soirées à écrire des poèmes.", "Ce soir j'ai passé deux heures à écrire un rapport."),
        ("Je revois ma grand-mère dans sa cuisine d'Rennes, ses chansons, l'odeur du café.", "Je vais voir ma grand-mère à Rennes samedi, j'apporterai du café."),
        ("En arrivant au chalet, tout m'est revenu : les hivers d'enfance, les luges dans la pente avec mes cousins, mon grand-père qui nous apprenait à faire du feu. Il y a vingt ans je passais toutes mes vacances de février ici. Je me souviens de l'odeur du bois et des tempêtes de neige.",
         "En arrivant au chalet, on a ouvert les volets, allumé le chauffage et déneigé l'entrée. Mes cousins sont arrivés vers midi, on a fait un feu dans la cheminée et mangé une raclette. L'après-midi, tempête, alors on a joué aux cartes près du poêle."),
        ("Je relis mes carnets d'il y a cinq ans. À l'époque j'étais commercial, je travaillais tard, je ne voyais presque pas mes amis. Je me rappelle cette fatigue de fond, les dimanches à attendre lundi. C'est fou comme j'étais une autre personne.",
         "Je relis mes carnets de cette semaine. En ce moment je travaille à l'atelier et je prépare un examen, je vois mes amis deux ou trois fois par semaine, et je dors bien. Les journées sont assez régulières, avec du sport le matin."),
        ("Mon grand-oncle est mort l'an dernier. Je repense souvent à nos parties de pêche quand j'étais petit, aux histoires de marin qu'il racontait. Je revois ses mains, sa façon de rire. Ces souvenirs reviennent par vagues.",
         "Mon grand-oncle a quatre-vingt-dix ans. On a prévu d'aller le voir à Noël avec toute la famille, de lui apporter un album photo et d'enregistrer ses histoires de marin. Je voudrais qu'on fasse ça avant qu'il soit trop tard."),
        ("En retrouvant Bastien, on a reparlé de nos premières années à Paris : la colocation minuscule, les soirées qui finissaient à l'aube, les petits boulots. On riait de ce qu'on était à vingt-trois ans. Ça me semble si loin.",
         "En retrouvant Bastien, on a parlé de nos vies à Paris aujourd'hui : son boulot, ma formation, les loyers qui montent. On se disait que la ville change vite et qu'il faut savoir s'y faire une place."),
        ("Souvenirs d'enfance :\n- les hivers au chalet\n- les luges\n- les tempêtes de février", "Programme au chalet :\n- ménage\n- courses\n- ski"),
        ("Il y a 10 ans :\n- commercial\n- coloc à Belleville\n- aucun sport", "Aujourd'hui :\n- formation\n- appart seul\n- natation tous les jours"),
        ("Cette chanson, et je suis de nouveau dans la Clio de mon père, sur la route des vacances.", "Cette chanson passait dans la voiture pendant qu'on allait à Ikea."),
        ("J'ai retrouvé une lettre de mes quinze ans, avec mes rêves et mes fautes d'orthographe.", "J'ai trouvé une lettre de la banque dans la boîte aux lettres."),
    ], "validation": [
        ("En retrouvant ces photos, je revois toute mon enfance dans cette maison.", "En triant ces photos, je les range par dossier."),
        ("Autrefois on se retrouvait tous chez Marc le vendredi, c'était notre rituel.", "Ce vendredi on se retrouve chez Marc à vingt heures."),
        ("Je me souviens de mes premiers mois à Paris, si seul.", "Aujourd'hui j'ai déjeuné seul à Paris."),
        ("Quand j'étais petit, mon grand-père m'apprenait les noms des oiseaux.", "Mon grand-père apprend les noms des oiseaux à mes neveux."),
        ("- souvenirs de lycée\n- la bande de l'époque\n- les concerts au garage", "- lycée de mon neveu\n- réunion parents\n- concert vendredi"),
        ("Il y a des années, j'ai traversé l'Espagne en stop ; je m'en souviens comme d'hier.", "Hier j'ai pris le train pour l'Espagne."),
    ]},
    "narrative": {"build": VARIETY["narrative"]["short"][:4] + VARIETY["narrative"]["long"][:3]
                  + VARIETY["narrative"]["list"][:2] + VARIETY["narrative"]["implicit"][:1] + [
        ("Le chien s'est mis à boiter, on l'a porté jusqu'à la voiture, puis le vétérinaire l'a examiné et il a fini par s'endormir.", "Soigner ce chien m'a fait réfléchir à notre rapport aux animaux vieillissants."),
        ("On s'est fait surprendre par la neige au col, on a mis les chaînes, puis on est redescendus au pas jusqu'au village.", "Ces tempêtes en montagne me rappellent qu'on ne contrôle pas grand-chose."),
        ("Arrivé à la mairie, j'ai cherché le bon guichet, demandé à l'accueil, puis j'ai trouvé le service au troisième étage.", "L'administration est un lieu où je me sens toujours un peu étranger."),
        ("Ce matin réunion à 9h, puis l'appli a planté, on a passé trois heures à réparer, et j'ai fini à 20h.", "Ces journées de crise montrent que notre architecture est trop fragile."),
        ("Hier soir dispute avec mon oncle : il a crié, j'ai claqué la porte, puis je suis allé marcher jusqu'au port.", "Avec mon oncle, je crois que je réagis à une vieille blessure plus qu'à ses mots."),
        ("Samedi : marché, déjeuner chez Yanis, sieste, puis soirée au bar jusqu'à deux heures.", "La théorie des jeux étudie les choix stratégiques entre plusieurs acteurs."),
    ], "validation": VARIETY["narrative"]["short"][4:6] + VARIETY["narrative"]["long"][3:4]
                   + VARIETY["narrative"]["list"][2:3] + VARIETY["narrative"]["implicit"][1:2] + [
        ("On est arrivés en Corse, on a récupéré la voiture, pris la route de la côte, puis dîné chez Ninon.", "La Corse me confronte à un rythme que je ne connaissais pas en ville."),
    ]},
}

assert all(len(p["build"]) == 16 and len(p["validation"]) == 6 for p in PAIRS.values())


# Accomplishment and future keep the design of their served pairs, which held up
# better on both rating sets than the contrasts above (kept here for the record).
# These extra pairs follow that design: a decision taken and kept vs a plain fact
# about the same thing; a projection vs the same thing already true today.
SERVED_STYLE_EXTRA = {
    "accomplishment": [
        ("J'ai tranché : je ne prends plus de missions le week-end, et je l'ai dit à mon chef.", "Mon chef m'a parlé des missions du week-end."),
        ("Décision prise et appliquée : j'ai résilié l'abonnement à la salle.", "L'abonnement à la salle coûte quarante euros par mois."),
        ("Désormais j'écris une heure chaque matin, et je m'y tiens depuis deux semaines.", "Le matin, j'écris parfois une heure."),
        ("J'ai enfin pris rendez-vous chez le dentiste pour la couronne.", "Le dentiste reçoit le mardi et le jeudi."),
        ("Je me suis engagé auprès de l'asso : je prends la trésorerie à partir de janvier.", "L'association cherche un trésorier depuis janvier."),
        ("C'est fait : j'ai envoyé le mail de démission et je pars en mars.", "Le mail de démission doit préciser la date de départ."),
        ("J'ai arrêté de fumer il y a un mois et je tiens bon.", "Beaucoup de gens essaient d'arrêter de fumer en janvier."),
        ("J'ai choisi mon sujet de mémoire et je l'ai déposé au secrétariat.", "Le secrétariat attend les sujets de mémoire avant le 15."),
    ],
    "future": [
        ("Un jour j'aimerais écrire un livre sur le travail des boulangers.", "J'écris un livre sur le travail des boulangers."),
        ("Plus tard, je me vois vivre près de la mer avec un petit bateau.", "Je vis près de la mer et j'ai un petit bateau."),
        ("J'espère que le site de l'asso aura des centaines de visiteurs d'ici un an.", "Le site de l'asso a quelques dizaines de visiteurs."),
        ("Quand j'aurai fini ma formation, je voudrais partir en voilier jusqu'en Grèce.", "Je fais de la voile sur le lac le dimanche."),
        ("Dans quelques années, on aura peut-être une maison avec un grand jardin.", "On a une maison avec un grand jardin."),
        ("J'imagine ma vie à quarante ans : moins de travail, plus de temps pour les amis.", "Ma vie aujourd'hui : beaucoup de travail, un peu de temps pour les amis."),
        ("Je rêve de monter une petite école d'écriture.", "Je donne un atelier d'écriture le jeudi."),
        ("À terme, j'aimerais partager mon temps entre la cuisine et l'enseignement.", "Je partage mon temps entre la cuisine et l'enseignement."),
    ],
}
