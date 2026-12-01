-- Round-4 sentence pairs for seven active dimensions, added to the served ones
-- (generated from playground/pipeline/atlas/active_pairs_seeds.py; evaluated
-- with active_pairs.py against blind ratings of 50 dev and 40 holdout entries).
-- emotional_load, contentment, insight, doubt, past, narrative: 16 build and 6
-- validation pairs each whose neutral side keeps the subject but varies the way
-- of writing (fact, analysis, open question, plan, decided version...).
-- accomplishment: 8 build pairs in the served design (decision kept vs fact).
-- future keeps its pairs. The worker embeds the new pairs and rebuilds the axes.

INSERT INTO atlas_dimension_pairs (dimension_id, purpose, position, clear_text, neutral_text) VALUES
    ('emotional_load', 'build', 10, 'En rentrant dans l''appart vide j''ai pleuré, elle me manque tellement.', 'En rentrant dans l''appart vide j''ai ouvert les fenêtres et rangé les courses.'),
    ('emotional_load', 'build', 11, 'Je suis terrifié à l''idée de rater la soutenance, j''en dors plus.', 'La soutenance approche, je me dis que c''est surtout un exercice de clarté.'),
    ('emotional_load', 'build', 12, 'Il a encore annulé au dernier moment, je suis furieux, j''ai envie de tout envoyer balader.', 'Il a encore annulé au dernier moment, ça me fait sourire, c''est tellement lui.'),
    ('emotional_load', 'build', 13, 'Mon genou me fait mal depuis trois jours et ça m''angoisse, j''imagine le pire.', 'Mon genou me fait mal depuis trois jours, je prends rendez-vous chez le kiné jeudi.'),
    ('emotional_load', 'build', 14, 'Je suis submergé, tout s''accumule et j''ai l''impression de couler.', 'Beaucoup de choses s''accumulent cette semaine : trois rendus et un déménagement.'),
    ('emotional_load', 'build', 15, 'Le message de mon père m''a mis dans une colère noire, il me rabaisse toujours.', 'Le message de mon père montre qu''il a du mal à comprendre mes choix d''études.'),
    ('emotional_load', 'build', 16, 'Depuis l''enterrement j''ai le cœur lourd, tout me paraît gris.', 'Depuis l''enterrement, je découvre plein de choses sur sa jeunesse en lisant ses lettres.'),
    ('emotional_load', 'build', 17, 'J''ai peur de ne jamais trouver de boulot, l''argent fond et je panique.', 'Je cherche un boulot : cette semaine j''envoie cinq candidatures et je relance deux contacts.'),
    ('emotional_load', 'build', 18, 'Journée bizarre. Le matin j''ai bossé sur le mémoire à la bibli, puis déjeuner rapide. En fin d''après-midi, coup de fil de ma sœur : maman a fait un malaise et elle est à l''hôpital. Depuis j''ai la boule au ventre, je n''arrive à penser à rien d''autre, j''ai pleuré dans le métro. J''ai peur de ce que les médecins vont dire demain.', 'Journée bizarre. Le matin j''ai bossé sur le mémoire à la bibli, puis déjeuner rapide. En fin d''après-midi, coup de fil de ma sœur : maman passe des examens à l''hôpital demain, c''est prévu depuis un moment. On a organisé qui l''accompagne, j''ai pris le métro pour rentrer et j''ai préparé à manger. Les résultats arriveront dans la semaine.'),
    ('emotional_load', 'build', 19, 'Réunion avec l''équipe ce matin. Le chef a présenté mon travail comme si c''était le sien, devant tout le monde. J''ai serré les dents mais je bouillais, j''avais envie de hurler. Toute la journée j''ai ruminé, je me suis senti humilié et impuissant. Ce soir encore j''ai le ventre noué rien que d''y penser.', 'Réunion avec l''équipe ce matin. Le chef a présenté le travail commun sans détailler qui avait fait quoi. Ça m''a fait réfléchir à la façon dont on rend visible le travail de chacun dans une équipe, et à ce que je pourrais proposer : un tableau des contributions, peut-être. Je vais en parler à la prochaine rétro.'),
    ('emotional_load', 'build', 20, 'Week-end chez mes parents. Dès le premier repas mon père a commencé à critiquer ma façon de vivre, et je me suis senti redevenir un ado. J''ai fini par m''énerver, porte claquée, et je suis resté dans ma chambre à me sentir minable et triste. Le dimanche j''avais juste envie de fuir.', 'Week-end chez mes parents. Dès le premier repas mon père a sorti ses vieilles photos de voyage et on a passé la soirée à les commenter. Je suis monté dans mon ancienne chambre retrouver mes posters d''ado. Le dimanche on a fait une longue balade en forêt.'),
    ('emotional_load', 'build', 21, 'Je n''en peux plus de ce chantier. Les ouvriers ont encore pris du retard, le devis a doublé et personne ne répond au téléphone. Je suis à bout, je dors mal, je me réveille à 4h en pensant à l''argent. J''ai l''impression que ça ne finira jamais.', 'Point sur le chantier. Les ouvriers ont pris du retard et le devis a été revu. Plan : appeler le chef de chantier lundi, demander un calendrier écrit, comparer avec un deuxième devis avant de signer quoi que ce soit. Je fixe une limite de budget et je m''y tiens.'),
    ('emotional_load', 'build', 22, '- angoisse depuis ce matin
- rendu de vendredi pas prêt
- je panique, je n''y arriverai pas', '- rendu de vendredi
- relire la partie 2
- envoyer à Paul jeudi'),
    ('emotional_load', 'build', 23, 'Ce qui me pèse :
- la dispute avec Léa
- la solitude le soir
- l''impression de tout rater', 'Ce que je note :
- la discussion avec Léa
- les soirées à la maison
- le rythme de la semaine'),
    ('emotional_load', 'build', 24, 'J''ai relu son message vingt fois et je n''ai pas réussi à manger de la journée.', 'J''ai relu son message et je lui ai répondu après le déjeuner.'),
    ('emotional_load', 'build', 25, 'Je me suis enfermé dans la salle de bain pour que personne ne m''entende.', 'Je me suis enfermé dans la salle de bain pour peindre les plinthes au calme.'),
    ('emotional_load', 'validation', 10, 'Je suis tellement en colère contre moi-même, j''ai tout gâché.', 'Je fais le bilan : certaines choses ont marché, d''autres moins.'),
    ('emotional_load', 'validation', 11, 'La nuit je tourne en rond, persuadé que tout va s''écrouler.', 'La nuit je dors bien depuis que j''ai repris le sport.'),
    ('emotional_load', 'validation', 12, 'Son départ me brise, je n''arrive pas à arrêter de pleurer.', 'Son départ est prévu en mars, on organise une petite fête.'),
    ('emotional_load', 'validation', 13, 'Encore une remarque humiliante en réunion, je bous de rage.', 'Encore une remarque en réunion sur le planning, on ajuste.'),
    ('emotional_load', 'validation', 14, '- stress énorme
- peur du rendez-vous
- envie de tout annuler', '- rendez-vous à 10h
- apporter les papiers
- prendre le bus 38'),
    ('emotional_load', 'validation', 15, 'Ça me ronge de ne pas savoir comment il va, je vérifie mon téléphone toutes les cinq minutes.', 'Je ne sais pas comment il va, je l''appellerai ce week-end.'),
    ('contentment', 'build', 4, 'Super soirée au bar avec les copains, ça m''a fait un bien fou.', 'Soirée au bar avec les copains, on est rentrés vers une heure.'),
    ('contentment', 'build', 5, 'Je suis vraiment content de ma journée, j''ai fait tout ce que je voulais.', 'J''ai fait tout ce que j''avais prévu aujourd''hui, case par case.'),
    ('contentment', 'build', 6, 'Dîner trop bon chez Inès, je me suis régalé, quel bonheur.', 'Dîner chez Inès, j''étais curieux de goûter sa recette éthiopienne.'),
    ('contentment', 'build', 7, 'Quelle chance d''avoir des amis pareils, je me sens tellement entouré.', 'Il faudrait que j''organise un dîner avec mes amis le mois prochain.'),
    ('contentment', 'build', 8, 'J''adore ces matins tranquilles au café, je savoure chaque minute.', 'Le matin je prends un café au comptoir avant d''aller bosser.'),
    ('contentment', 'build', 9, 'La balade en vélo au bord de l''eau était délicieuse, j''étais heureux.', 'La balade en vélo au bord de l''eau fait 40 km, le parcours est plat et bien balisé.'),
    ('contentment', 'build', 10, 'Ravi de mon nouveau vélo, je n''arrête pas de le regarder.', 'J''ai reçu mon nouveau vélo, il faudra régler la selle.'),
    ('contentment', 'build', 11, 'Trop content : mon vieux chien remarche, il dort à mes pieds en soupirant d''aise.', 'Le chien dort à mes pieds depuis une heure.'),
    ('contentment', 'build', 12, 'Dimanche parfait. Grasse mat, puis marché avec Zoé, on a acheté des fraises et du fromage. L''après-midi on a lu au parc au soleil, j''avais l''impression que le temps s''arrêtait. Le soir petit dîner sur le balcon. Je me sens tellement bien, reconnaissant pour ces moments simples.', 'Dimanche. Grasse mat, puis marché avec Zoé, on a acheté des fraises et du fromage. L''après-midi on a lu au parc, il faisait vingt-deux degrés. Le soir petit dîner sur le balcon, puis j''ai préparé mon sac pour lundi et vérifié l''heure du train.'),
    ('contentment', 'build', 13, 'Gros rendu de projet aujourd''hui. On a présenté au client, et ça s''est super bien passé. Franchement je suis fier et heureux, ça faisait des semaines qu''on bossait dessus, et voir leurs têtes contentes m''a fait un bien fou. J''ai fêté ça avec l''équipe autour d''un verre, quelle belle journée.', 'Gros rendu de projet aujourd''hui. On a présenté au client, la réunion a duré deux heures. Je me dis qu''on aurait pu mieux répartir la présentation entre nous, et que les questions sur le budget méritaient une slide dédiée. On fera un retour d''expérience avec l''équipe la semaine prochaine.'),
    ('contentment', 'build', 14, 'Retrouvailles avec Bastien après six mois. On a marché tout l''après-midi dans Paris en parlant de tout, j''avais oublié à quel point on rigole ensemble. Je suis rentré le cœur léger, plein de gratitude pour cette amitié.', 'Retrouvailles avec Bastien après six mois. On a marché tout l''après-midi dans Paris, il m''a expliqué son nouveau travail dans l''énergie, très technique, je posais plein de questions. Je suis rentré en métro en relisant mes notes sur le sujet.'),
    ('contentment', 'build', 15, 'Les vacances à la mer se terminent. Tous les jours baignade, sieste, glaces, parties de cartes le soir. J''ai adoré chaque moment, je me sens reposé et vraiment heureux, ça faisait longtemps.', 'Les vacances à la mer se terminent. Demain il faudra ranger la maison, rendre les clés à neuf heures et prendre la route avant les bouchons. À la rentrée je dois reprendre le dossier de financement et voir le dentiste.'),
    ('contentment', 'build', 16, 'Bilan de la semaine :
- super soirée chez Yanis
- footing au soleil, génial
- je suis content', 'Semaine :
- soirée chez Yanis
- footing mardi
- courses samedi'),
    ('contentment', 'build', 17, 'Trucs qui m''ont rendu heureux :
- le concert
- l''appel de mamie
- le pain chaud ce matin', 'Trucs à faire :
- réserver le concert
- appeler mamie
- acheter du pain'),
    ('contentment', 'build', 18, 'Je suis rentré en sifflotant, avec l''envie de serrer tout le monde dans mes bras.', 'Je suis rentré en bus et j''ai salué le gardien.'),
    ('contentment', 'build', 19, 'J''ai fait durer le café en terrasse une heure de plus, juste pour profiter de la lumière.', 'J''ai pris un café en terrasse en attendant l''ouverture de la poste.'),
    ('contentment', 'validation', 4, 'Quelle belle journée, je me sens comblé.', 'Journée ordinaire, rien de particulier à signaler.'),
    ('contentment', 'validation', 5, 'Merci la vie pour ce week-end au calme, je me suis régalé.', 'Le week-end au calme m''a permis d''avancer sur le rangement.'),
    ('contentment', 'validation', 6, 'Trop heureux de voir que des gens écoutent mon podcast !', 'Des gens écoutent mon podcast, il faudra regarder les statistiques.'),
    ('contentment', 'validation', 7, 'Le repas de famille était génial, j''ai adoré revoir tout le monde.', 'Le repas de famille réunissait une vingtaine de personnes.'),
    ('contentment', 'validation', 8, '- soleil
- bonne bouffe
- je suis bien', '- soleil
- bonne bouffe
- rendez-vous à 15h'),
    ('contentment', 'validation', 9, 'Je savoure : le mémoire est rendu et j''ai enfin du temps pour moi.', 'Le mémoire est rendu ; prochaine étape, préparer la soutenance.'),
    ('insight', 'build', 4, 'Je comprends enfin que j''évite les conflits parce que j''ai peur d''être rejeté.', 'J''évite souvent les conflits avec mes collègues.'),
    ('insight', 'build', 5, 'Je réalise que si je procrastine, c''est parce que j''ai peur que le résultat soit mauvais.', 'Pourquoi est-ce que je procrastine autant ? Je ne sais pas.'),
    ('insight', 'build', 6, 'En fait ma colère contre lui venait surtout de ma propre fatigue.', 'Je suis en colère contre lui et très fatigué.'),
    ('insight', 'build', 7, 'Ce que je comprends aujourd''hui, c''est que je dors mieux quand je coupe les écrans tôt.', 'Aujourd''hui je vais couper les écrans à vingt et une heures.'),
    ('insight', 'build', 8, 'Je me rends compte que je remets toujours à plus tard ce qui me fait peur.', 'J''ai remis à plus tard l''appel au plombier.'),
    ('insight', 'build', 9, 'Tout s''éclaire : je m''ennuie au travail parce que je n''apprends plus rien.', 'Je m''ennuie au travail ; est-ce le poste, l''équipe, moi ? Aucune idée.'),
    ('insight', 'build', 10, 'J''ai compris que ce n''était pas la ville qui me pesait, mais le rythme que je m''impose.', 'La ville me pèse, je me sens oppressé dans le métro.'),
    ('insight', 'build', 11, 'Je vois maintenant que le problème de l''organisation venait de deux rôles mélangés.', 'Je dois revoir l''organisation : séparer les deux rôles la semaine prochaine.'),
    ('insight', 'build', 12, 'Longue balade seul en forêt. Au bout d''une heure de marche, quelque chose s''est dénoué : j''ai compris que si je remplis tous mes week-ends, c''est pour ne pas me retrouver face à la question de ce que je veux vraiment. Le vide me fait peur, alors je l''évite. Ça me paraît évident maintenant, et ça change ma façon de voir mes semaines.', 'Longue balade seul en forêt. Au bout d''une heure de marche je suis arrivé à l''étang, j''ai mangé mon sandwich sur un tronc et regardé les canards. Mes week-ends sont souvent très remplis, celui-là était plus calme. Retour en fin d''après-midi par le chemin des crêtes.'),
    ('insight', 'build', 13, 'Discussion avec Margaux hier soir. En l''écoutant parler de son frère, j''ai réalisé que je reproduis exactement la même chose avec ma sœur : je joue le rôle de celui qui sait, pour ne pas montrer que j''ai besoin d''elle. Ça m''a frappé d''un coup. Je comprends mieux nos disputes maintenant.', 'Discussion avec Margaux hier soir. Elle m''a parlé de son frère, de leurs disputes, et ça m''a fait penser à ma sœur. Est-ce qu''on se ressemble, elle et moi, dans nos familles ? Je ne sais pas trop. On a continué à discuter jusqu''à minuit sans vraiment conclure.'),
    ('insight', 'build', 14, 'Encore une journée où j''ai tourné en rond sur le mémoire. Mais ce soir, en relisant mes notes, j''ai compris d''où venait le blocage : j''essaie d''écrire la théorie avant d''avoir clarifié le terrain. C''est l''ordre qui est faux, pas moi. Ça me soulage de le voir aussi clairement.', 'Encore une journée où j''ai tourné en rond sur le mémoire. Ce soir, en relisant mes notes, je me suis senti découragé et un peu perdu, avec l''impression d''avoir trop de pistes. J''ai fermé l''ordinateur et je suis allé courir pour me changer les idées.'),
    ('insight', 'build', 15, 'Rendez-vous avec mon encadrant. En l''entendant reformuler mon projet, j''ai saisi que mon vrai sujet n''est pas l''histoire des jardins ouvriers, mais la manière dont les habitants s''approprient un lieu. Tout le reste s''organise autour de ça. C''est une vraie découverte pour moi.', 'Rendez-vous avec mon encadrant. Il m''a demandé de reformuler mon projet et de lui envoyer un plan détaillé d''ici trois semaines. Prochaines étapes : finir les entretiens, ficher deux livres, rédiger l''introduction. Je bloque mes matinées pour ça.'),
    ('insight', 'build', 16, 'Ce que j''ai compris cette semaine :
- je dis oui pour être aimé
- la fatigue me rend injuste
- j''ai besoin de solitude pour créer', 'Ce qui s''est passé cette semaine :
- j''ai dit oui à trois projets
- j''étais fatigué
- j''ai passé du temps seul'),
    ('insight', 'build', 17, 'Leçons du chantier :
- commander les matériaux tôt
- les retards viennent de ma peur de trancher', 'Notes du chantier :
- livraison prévue en juin
- matériaux à commander'),
    ('insight', 'build', 18, 'D''un coup, tout ce qui m''arrivait ces derniers mois a pris sens.', 'Ces derniers mois, il m''est arrivé beaucoup de choses.'),
    ('insight', 'build', 19, 'Le déclic est venu en relisant mon journal de l''an dernier : je refais les mêmes choix.', 'En relisant mon journal de l''an dernier, j''ai retrouvé les mêmes lieux de vacances.'),
    ('insight', 'validation', 4, 'Je réalise que j''ai peur de réussir, pas d''échouer.', 'J''ai peur de l''examen de lundi.'),
    ('insight', 'validation', 5, 'C''est en rangeant le grenier que j''ai compris pourquoi je garde tout : j''ai peur d''oublier.', 'J''ai rangé le grenier et gardé les cartons de photos.'),
    ('insight', 'validation', 6, 'En fait, ce qui me fatigue dans ces réunions, c''est de devoir jouer un rôle.', 'Ces réunions me fatiguent ; je ne sais pas vraiment pourquoi.'),
    ('insight', 'validation', 7, 'Je comprends maintenant pourquoi le planning de l''équipe était si compliqué : je voulais tout prévoir.', 'Le planning de l''équipe est compliqué, il faudra le simplifier.'),
    ('insight', 'validation', 8, '- compris : je fuis les conflits
- compris : je m''épuise à plaire', '- conflit avec Paul
- soirée épuisante'),
    ('insight', 'validation', 9, 'D''un coup j''ai saisi que ce projet ne me plaisait plus depuis des mois.', 'Le projet a été présenté à l''équipe en mai.'),
    ('doubt', 'build', 4, 'Je ne sais pas si je dois accepter ce poste, je change d''avis toutes les heures.', 'J''accepte ce poste, ma décision est prise.'),
    ('doubt', 'build', 5, 'Est-ce que je suis vraiment fait pour l''enseignement ? Je n''en suis plus sûr.', 'J''enseigne depuis deux ans, au collège du quartier.'),
    ('doubt', 'build', 6, 'J''hésite encore entre partir jeudi ou vendredi, les deux ont des avantages.', 'Je pars vendredi : train de 8h, arrivée à midi.'),
    ('doubt', 'build', 7, 'Peut-être que je me suis trompé sur toute la ligne avec ce projet.', 'Ce projet m''a appris à mieux découper mon travail.'),
    ('doubt', 'build', 8, 'Je ne sais plus quoi penser de notre relation, je suis perdu.', 'Je sais ce que je veux dans notre relation et je lui ai dit.'),
    ('doubt', 'build', 9, 'Je doute du plan de mon roman, rien ne me semble tenir.', 'Le plan de mon roman compte trois parties et douze chapitres.'),
    ('doubt', 'build', 10, 'Aller au rassemblement ou pas ? Je n''arrive pas à trancher.', 'Demain je vais au rassemblement avec Romane, départ à 14h.'),
    ('doubt', 'build', 11, 'Je me demande si j''ai bien fait de quitter Paris.', 'Quitter Paris m''a permis de retrouver un rythme plus calme.'),
    ('doubt', 'build', 12, 'Grosse question depuis une semaine : est-ce que je reprends un CDI ou est-ce que je continue en freelance ? D''un côté la sécurité, de l''autre la liberté. Chaque fois que je penche d''un côté, je trouve une raison de revenir en arrière. J''ai fait des listes, demandé conseil, et je ne suis toujours pas plus avancé. Je ne sais vraiment pas.', 'Grosse question tranchée cette semaine : je reprends un CDI. J''ai comparé la sécurité et la liberté, fait des listes et demandé conseil, et le CDI l''emporte nettement pour les deux prochaines années. J''ai signé lundi, je commence le premier du mois. Ça clarifie beaucoup de choses.'),
    ('doubt', 'build', 13, 'Le comité a rendu son avis sur l''article. Ils demandent de grosses révisions. Je relis mon texte et je ne sais plus s''il vaut quelque chose : peut-être que l''argument central ne tient pas, peut-être que je n''ai pas le niveau. Faut-il tout réécrire, ou abandonner et passer à autre chose ? Je doute de tout.', 'Le comité a rendu son avis sur l''article. Ils demandent des révisions sur la méthode et la bibliographie, avec trois remarques détaillées. Le délai est de deux mois. J''ai classé les remarques par ordre d''importance et prévu de reprendre la section deux en premier.'),
    ('doubt', 'build', 14, 'Déménagement dans dix jours et toujours rien de décidé. Je garde le canapé ou pas ? Je loue un camion ou je paie des déménageurs ? Est-ce que je pars un samedi ou en semaine ? À chaque option je trouve un inconvénient, et ça me prend la tête. Je sais pas, vraiment je sais pas.', 'Déménagement dans dix jours. Programme : je vends le canapé, je loue un camion pour le samedi, et mes frères viennent aider. Les cartons sont commandés. Il reste juste à prévenir la banque.'),
    ('doubt', 'build', 15, 'Ce soir, à la terrasse, Bastien m''a demandé si j''étais heureux dans ce que je fais. Je n''ai pas su répondre. Est-ce que ce travail a du sens ? Est-ce que je reste par confort ? Je n''arrive pas à démêler ce que je veux vraiment de ce que je crois devoir vouloir.', 'Ce soir, à la terrasse, Bastien m''a demandé si j''étais heureux dans ce que je fais. Je lui ai expliqué ce qui me plaît dans ce travail : l''autonomie, les gens, le fait d''apprendre. On a parlé de son nouveau poste, puis on a commandé une deuxième tournée.'),
    ('doubt', 'build', 16, 'Options :
- rester ? partir ?
- aucune idée
- je change d''avis tous les jours', 'Décision :
- je reste
- je préviens l''équipe lundi
- je pose mes congés'),
    ('doubt', 'build', 17, 'Questions :
- est-ce le bon moment ?
- est-ce que j''en ai envie ?
- et si je me trompe ?', 'Points :
- c''est le bon moment
- j''en ai envie
- le budget est prêt'),
    ('doubt', 'build', 18, 'J''ai écrit le mail de démission, puis je l''ai mis en brouillon, puis je l''ai supprimé.', 'J''ai écrit le mail de démission et je l''ai envoyé à 9h.'),
    ('doubt', 'build', 19, 'Devant le rayon, j''ai pris le pull, je l''ai reposé, repris, et je suis reparti sans rien.', 'Devant le rayon, j''ai pris le pull bleu et je suis passé en caisse.'),
    ('doubt', 'validation', 4, 'Je ne suis pas certain que ce déménagement soit une bonne idée.', 'Le déménagement est prévu pour le mois d''août.'),
    ('doubt', 'validation', 5, 'J''hésite encore : rester ou partir, je change d''avis chaque heure.', 'J''ai décidé de rester, c''est réglé.'),
    ('doubt', 'validation', 6, 'Est-ce que je fais fausse route avec cette appli ? Je ne sais pas.', 'L''appli compte maintenant cent utilisateurs.'),
    ('doubt', 'validation', 7, 'Peut-être que je me trompe sur elle, je n''arrive pas à trancher.', 'Je l''ai rencontrée au mariage de Paul.'),
    ('doubt', 'validation', 8, '- CDI ou freelance ??
- je ne sais pas', '- CDI signé
- début le 1er'),
    ('doubt', 'validation', 9, 'Je ne sais pas si je dois l''appeler ou attendre qu''il le fasse.', 'Je l''appelle demain soir après le travail.'),
    ('past', 'build', 6, 'Ça me rappelle les étés chez ma grand-mère, quand on mangeait des figues sous l''arbre.', 'Ce midi j''ai mangé des figues sous l''arbre du jardin.'),
    ('past', 'build', 7, 'Quand j''avais quinze ans, je rêvais déjà de vivre au bord de la mer.', 'Je vis au bord de la mer pour le travail.'),
    ('past', 'build', 8, 'Je repense à nos années de fac, tout semblait possible à l''époque.', 'Ce matin j''étais à la fac, cours de 9h à midi.'),
    ('past', 'build', 9, 'Il y a dix ans, à la même période, je venais d''arriver à Paris sans connaître personne.', 'Dans dix jours j''arrive à Marseille, je ne connais personne là-bas.'),
    ('past', 'build', 10, 'Mon père m''emmenait pêcher le dimanche, je revois encore sa vieille casquette.', 'Dimanche je suis allé pêcher avec mon père, on a pris deux truites.'),
    ('past', 'build', 11, 'Je me souviens de mon premier jour de travail, j''avais tellement peur.', 'Le premier jour de travail est souvent intimidant pour tout le monde.'),
    ('past', 'build', 12, 'À l''époque du lycée, je passais mes soirées à écrire des poèmes.', 'Ce soir j''ai passé deux heures à écrire un rapport.'),
    ('past', 'build', 13, 'Je revois ma grand-mère dans sa cuisine d''Rennes, ses chansons, l''odeur du café.', 'Je vais voir ma grand-mère à Rennes samedi, j''apporterai du café.'),
    ('past', 'build', 14, 'En arrivant au chalet, tout m''est revenu : les hivers d''enfance, les luges dans la pente avec mes cousins, mon grand-père qui nous apprenait à faire du feu. Il y a vingt ans je passais toutes mes vacances de février ici. Je me souviens de l''odeur du bois et des tempêtes de neige.', 'En arrivant au chalet, on a ouvert les volets, allumé le chauffage et déneigé l''entrée. Mes cousins sont arrivés vers midi, on a fait un feu dans la cheminée et mangé une raclette. L''après-midi, tempête, alors on a joué aux cartes près du poêle.'),
    ('past', 'build', 15, 'Je relis mes carnets d''il y a cinq ans. À l''époque j''étais commercial, je travaillais tard, je ne voyais presque pas mes amis. Je me rappelle cette fatigue de fond, les dimanches à attendre lundi. C''est fou comme j''étais une autre personne.', 'Je relis mes carnets de cette semaine. En ce moment je travaille à l''atelier et je prépare un examen, je vois mes amis deux ou trois fois par semaine, et je dors bien. Les journées sont assez régulières, avec du sport le matin.'),
    ('past', 'build', 16, 'Mon grand-oncle est mort l''an dernier. Je repense souvent à nos parties de pêche quand j''étais petit, aux histoires de marin qu''il racontait. Je revois ses mains, sa façon de rire. Ces souvenirs reviennent par vagues.', 'Mon grand-oncle a quatre-vingt-dix ans. On a prévu d''aller le voir à Noël avec toute la famille, de lui apporter un album photo et d''enregistrer ses histoires de marin. Je voudrais qu''on fasse ça avant qu''il soit trop tard.'),
    ('past', 'build', 17, 'En retrouvant Bastien, on a reparlé de nos premières années à Paris : la colocation minuscule, les soirées qui finissaient à l''aube, les petits boulots. On riait de ce qu''on était à vingt-trois ans. Ça me semble si loin.', 'En retrouvant Bastien, on a parlé de nos vies à Paris aujourd''hui : son boulot, ma formation, les loyers qui montent. On se disait que la ville change vite et qu''il faut savoir s''y faire une place.'),
    ('past', 'build', 18, 'Souvenirs d''enfance :
- les hivers au chalet
- les luges
- les tempêtes de février', 'Programme au chalet :
- ménage
- courses
- ski'),
    ('past', 'build', 19, 'Il y a 10 ans :
- commercial
- coloc à Belleville
- aucun sport', 'Aujourd''hui :
- formation
- appart seul
- natation tous les jours'),
    ('past', 'build', 20, 'Cette chanson, et je suis de nouveau dans la Clio de mon père, sur la route des vacances.', 'Cette chanson passait dans la voiture pendant qu''on allait à Ikea.'),
    ('past', 'build', 21, 'J''ai retrouvé une lettre de mes quinze ans, avec mes rêves et mes fautes d''orthographe.', 'J''ai trouvé une lettre de la banque dans la boîte aux lettres.'),
    ('past', 'validation', 5, 'En retrouvant ces photos, je revois toute mon enfance dans cette maison.', 'En triant ces photos, je les range par dossier.'),
    ('past', 'validation', 6, 'Autrefois on se retrouvait tous chez Marc le vendredi, c''était notre rituel.', 'Ce vendredi on se retrouve chez Marc à vingt heures.'),
    ('past', 'validation', 7, 'Je me souviens de mes premiers mois à Paris, si seul.', 'Aujourd''hui j''ai déjeuné seul à Paris.'),
    ('past', 'validation', 8, 'Quand j''étais petit, mon grand-père m''apprenait les noms des oiseaux.', 'Mon grand-père apprend les noms des oiseaux à mes neveux.'),
    ('past', 'validation', 9, '- souvenirs de lycée
- la bande de l''époque
- les concerts au garage', '- lycée de mon neveu
- réunion parents
- concert vendredi'),
    ('past', 'validation', 10, 'Il y a des années, j''ai traversé l''Espagne en stop ; je m''en souviens comme d''hier.', 'Hier j''ai pris le train pour l''Espagne.'),
    ('narrative', 'build', 6, 'On a pris le ferry à sept heures, déjeuné sur le port, puis loué des vélos pour faire le tour de l''île.', 'Les îles m''attirent parce que la mer y pose une limite que je n''ai pas ailleurs.'),
    ('narrative', 'build', 7, 'Je suis passé chez Paul, on a bu un café, puis on est allés chercher sa fille à l''école.', 'Mon amitié avec Paul m''apprend que la fidélité se construit dans les petits gestes.'),
    ('narrative', 'build', 8, 'Le réveil a sonné, j''ai couru jusqu''au bus, raté la correspondance et marché vingt minutes.', 'Je me demande pourquoi je suis toujours en retard, comme si je refusais l''horaire imposé.'),
    ('narrative', 'build', 9, 'Au concert, le groupe a joué deux heures, puis on a attendu le dernier métro sous la pluie.', 'La musique live me rappelle que certains moments ne valent que parce qu''ils ne reviennent pas.'),
    ('narrative', 'build', 10, 'Samedi, réveil à huit heures. On a chargé la voiture, pris l''autoroute vers Annecy et fait une pause à Mâcon pour déjeuner. En arrivant, on a posé les sacs au gîte, loué un pédalo et fait le tour du lac jusqu''au coucher du soleil. Le soir, fondue au village, puis retour à pied sous les étoiles.', 'Ce week-end à Annecy m''a fait réfléchir. Je remarque que je n''arrive à me reposer que loin de chez moi, comme si mon appartement était associé au travail. Peut-être que j''ai besoin de mieux séparer les espaces, ou d''accepter que le repos demande un déplacement. Je me demande ce que ça dit de ma manière de vivre.'),
    ('narrative', 'build', 11, 'Journée au tribunal pour le dossier de mon père. On est arrivés à neuf heures, on a attendu dans le couloir, l''avocate nous a briefés, puis l''audience a duré quarante minutes. Ensuite on a déjeuné dans une brasserie et je l''ai ramené chez lui en voiture.', 'Accompagner mon père au tribunal a déplacé quelque chose. Pour la première fois, c''est moi qui le protégeais. Je crois que nos rôles s''inversent lentement, et je ne sais pas encore si j''y suis prêt. Cette responsabilité me fait peur, mais elle me rapproche aussi de lui.'),
    ('narrative', 'build', 12, 'Lundi, j''ai commencé le stage de poterie. Le professeur nous a montré le tour, j''ai raté trois bols, puis j''en ai réussi un petit. À midi on a mangé dans la cour avec les autres stagiaires. L''après-midi, émaillage et nettoyage de l''atelier.', 'Le stage de poterie m''interroge sur mon rapport à l''échec. Rater un bol ne me coûte rien, alors pourquoi rater au travail me paraît-il si grave ? Peut-être que c''est le regard des autres que je crains, plus que l''erreur elle-même. La terre m''apprend à recommencer sans me juger.'),
    ('narrative', 'build', 13, 'Samedi :
- 8h départ
- pause à Mâcon
- pédalo sur le lac
- fondue au village', 'Pensées du week-end :
- je ne me repose que loin de chez moi
- séparer travail et maison ?
- le repos demande un déplacement'),
    ('narrative', 'build', 14, 'Tribunal :
- 9h arrivée
- attente couloir
- audience 40 min
- brasserie, retour', 'Tribunal, ce que je retiens :
- les rôles s''inversent
- je le protège maintenant
- peur mais rapprochement'),
    ('narrative', 'build', 15, 'Gare, café, quai trois, le train part, la vitre est sale, Dijon.', 'Les trains ont toujours été pour moi des lieux de pensée plus que de passage.'),
    ('narrative', 'build', 16, 'Le chien s''est mis à boiter, on l''a porté jusqu''à la voiture, puis le vétérinaire l''a examiné et il a fini par s''endormir.', 'Soigner ce chien m''a fait réfléchir à notre rapport aux animaux vieillissants.'),
    ('narrative', 'build', 17, 'On s''est fait surprendre par la neige au col, on a mis les chaînes, puis on est redescendus au pas jusqu''au village.', 'Ces tempêtes en montagne me rappellent qu''on ne contrôle pas grand-chose.'),
    ('narrative', 'build', 18, 'Arrivé à la mairie, j''ai cherché le bon guichet, demandé à l''accueil, puis j''ai trouvé le service au troisième étage.', 'L''administration est un lieu où je me sens toujours un peu étranger.'),
    ('narrative', 'build', 19, 'Ce matin réunion à 9h, puis l''appli a planté, on a passé trois heures à réparer, et j''ai fini à 20h.', 'Ces journées de crise montrent que notre architecture est trop fragile.'),
    ('narrative', 'build', 20, 'Hier soir dispute avec mon oncle : il a crié, j''ai claqué la porte, puis je suis allé marcher jusqu''au port.', 'Avec mon oncle, je crois que je réagis à une vieille blessure plus qu''à ses mots.'),
    ('narrative', 'build', 21, 'Samedi : marché, déjeuner chez Yanis, sieste, puis soirée au bar jusqu''à deux heures.', 'La théorie des jeux étudie les choix stratégiques entre plusieurs acteurs.'),
    ('narrative', 'validation', 5, 'Ma mère a appelé, je suis descendu à la pharmacie, puis je lui ai apporté ses médicaments.', 'Prendre soin de ma mère change ma façon de penser ce que je dois à mes parents.'),
    ('narrative', 'validation', 6, 'Ce matin j''ai vidé le grenier, trouvé mes cahiers d''école et tout descendu à la cave.', 'Retrouver ses vieux cahiers, c''est mesurer combien on a changé sans s''en rendre compte.'),
    ('narrative', 'validation', 7, 'Hier soir, Justine a sonné à vingt et une heures. On a ouvert une bouteille, elle m''a raconté sa rupture, on a commandé des sushis et regardé un vieux film. Elle a dormi sur le canapé et je lui ai fait des crêpes ce matin avant qu''elle reparte.', 'La rupture de Justine me fait penser à mes propres histoires. Je me rends compte que j''ai souvent quitté avant d''être quitté, par peur. L''amitié me semble plus solide que l''amour, peut-être parce qu''elle demande moins de promesses. Je ne sais pas si c''est de la sagesse ou de la prudence.'),
    ('narrative', 'validation', 8, 'Stage poterie J1
• démo du tour
• 3 bols ratés, 1 réussi
• émaillage l''aprem', 'Stage poterie, réflexions
• rater sans que ça coûte
• pourquoi l''échec au travail pèse plus ?
• le regard des autres'),
    ('narrative', 'validation', 9, 'Elle entre, pose son sac, m''embrasse, file sous la douche.', 'Il y a chez elle une douceur qui rend les retours plus simples.'),
    ('narrative', 'validation', 10, 'On est arrivés en Corse, on a récupéré la voiture, pris la route de la côte, puis dîné chez Ninon.', 'La Corse me confronte à un rythme que je ne connaissais pas en ville.'),
    ('accomplishment', 'build', 4, 'J''ai tranché : je ne prends plus de missions le week-end, et je l''ai dit à mon chef.', 'Mon chef m''a parlé des missions du week-end.'),
    ('accomplishment', 'build', 5, 'Décision prise et appliquée : j''ai résilié l''abonnement à la salle.', 'L''abonnement à la salle coûte quarante euros par mois.'),
    ('accomplishment', 'build', 6, 'Désormais j''écris une heure chaque matin, et je m''y tiens depuis deux semaines.', 'Le matin, j''écris parfois une heure.'),
    ('accomplishment', 'build', 7, 'J''ai enfin pris rendez-vous chez le dentiste pour la couronne.', 'Le dentiste reçoit le mardi et le jeudi.'),
    ('accomplishment', 'build', 8, 'Je me suis engagé auprès de l''asso : je prends la trésorerie à partir de janvier.', 'L''association cherche un trésorier depuis janvier.'),
    ('accomplishment', 'build', 9, 'C''est fait : j''ai envoyé le mail de démission et je pars en mars.', 'Le mail de démission doit préciser la date de départ.'),
    ('accomplishment', 'build', 10, 'J''ai arrêté de fumer il y a un mois et je tiens bon.', 'Beaucoup de gens essaient d''arrêter de fumer en janvier.'),
    ('accomplishment', 'build', 11, 'J''ai choisi mon sujet de mémoire et je l''ai déposé au secrétariat.', 'Le secrétariat attend les sujets de mémoire avant le 15.');
