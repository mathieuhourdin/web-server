"""Round-3 exploratory dimensions: synthetic French minimal pairs, no private text.

These are served as `exploratory` (not blind-checked) so they can be judged in
use. Each entry: label, family (primary tag), tags (secondary), kind,
description, 4 build pairs, 3 validation pairs on other topics. Bipolar pairs
are (pole A, pole B); unipolar pairs are (clear, neutral twin).
"""


def dim(label, family, tags, description, build, validation, kind="unipolar"):
    return dict(label=label, family=family, tags=tags, description=description, kind=kind,
                build=build, validation=validation)


ROUND3 = {
    # ---- emotion -------------------------------------------------------------
    "valence": dim("Positive ↔ negative mood", "emotion", ["valence", "affect"],
        "Overall mood: upbeat (1) versus low (0) about the same kind of situation.", [
        ("Journée au parc avec les enfants, on a ri tout l'après-midi, j'étais heureux.", "Journée au parc avec les enfants, j'étais triste et vidé tout l'après-midi."),
        ("Le projet avance, je me sens léger et plein d'envie.", "Le projet avance, mais je me sens lourd et sans envie."),
        ("Dîner avec Paul, quel bonheur de le retrouver.", "Dîner avec Paul, je n'avais pas le cœur à parler."),
        ("Réveil sous le soleil, tout me semble possible aujourd'hui.", "Réveil sous la pluie, rien ne me donne envie aujourd'hui."),
    ], [
        ("Le concert était génial, je suis rentré en chantant.", "Après le concert je suis rentré seul, la tête basse."),
        ("Ma sœur a appelé, ça m'a mis de bonne humeur pour la soirée.", "Ma sœur a appelé et ça m'a plombé pour la soirée."),
        ("Belle sortie vélo, je déborde d'énergie.", "Sortie vélo pénible, je n'ai plus goût à rien."),
    ], kind="bipolar"),
    "sadness": dim("Sadness", "emotion", ["negative", "affect"],
        "Sorrow, grief, feeling low.", [
        ("Depuis son départ la maison est vide et j'ai le cœur gros.", "Depuis son départ la maison est plus calme le soir."),
        ("J'ai pleuré en relisant ses lettres.", "J'ai rangé ses lettres dans une boîte."),
        ("Je me sens triste sans vraiment savoir pourquoi ce soir.", "Je suis à la maison ce soir sans programme particulier."),
        ("Ça me brise de le voir si malade.", "Je l'ai vu à l'hôpital, il est en traitement."),
    ], [
        ("Le chat est mort ce matin, je n'arrive pas à m'en remettre.", "Le chat est chez le vétérinaire ce matin."),
        ("Une tristesse sourde me suit toute la journée.", "Une réunion me suit toute la journée dans l'agenda."),
        ("Les adieux à la gare m'ont serré la gorge.", "Les adieux à la gare ont été rapides."),
    ]),
    "anxiety": dim("Anxiety", "emotion", ["negative", "affect"],
        "Worry, apprehension, fear of what may happen.", [
        ("J'angoisse à l'idée de l'entretien demain, je n'arrive pas à dormir.", "J'ai un entretien demain à dix heures."),
        ("J'ai peur que tout s'écroule si je rate cette échéance.", "L'échéance est fixée à la fin du mois."),
        ("Mon cœur s'emballe dès que je pense à l'argent.", "Je fais mes comptes une fois par mois."),
        ("Et s'il lui était arrivé quelque chose ? Je tourne en rond.", "Il est rentré tard, vers minuit."),
    ], [
        ("Les résultats arrivent vendredi, j'ai une boule au ventre.", "Les résultats arrivent vendredi par mail."),
        ("Je stresse pour le déménagement, tout va mal se passer.", "Le déménagement est prévu samedi matin."),
        ("La moindre notification me fait sursauter, je suis à cran.", "Les notifications arrivent sur mon téléphone."),
    ]),
    "anger": dim("Anger / irritation", "emotion", ["negative", "affect"],
        "Anger, irritation, being fed up with someone or something.", [
        ("Il m'a encore coupé la parole, ça me rend dingue.", "Il a pris la parole après moi."),
        ("Ils ont annulé sans prévenir, je suis furieux.", "Ils ont annulé et proposé une autre date."),
        ("Ça me saoule, personne ne range jamais rien ici.", "On range la cuisine chacun son tour."),
        ("J'ai envie de tout envoyer balader tellement ça m'énerve.", "J'ai envoyé le dossier par la poste."),
    ], [
        ("Le service client m'a raccroché au nez, j'enrage.", "Le service client m'a rappelé dans l'après-midi."),
        ("Franchement ça me gonfle qu'il ne réponde jamais.", "Il répond en général le lendemain."),
        ("J'ai claqué la porte, j'en pouvais plus de ses remarques.", "J'ai fermé la porte en sortant."),
    ]),
    "pride": dim("Pride", "emotion", ["positive", "self"],
        "Being proud of oneself or of something one made.", [
        ("J'ai fini le tableau et franchement je suis fier de moi.", "J'ai accroché le tableau au salon."),
        ("Ma première course de dix kilomètres, je n'en reviens pas de l'avoir fait.", "La course de dix kilomètres part à neuf heures."),
        ("Le potager donne enfin, je suis fier de ce que j'ai fait pousser.", "Le potager est au fond du jardin."),
        ("J'ai osé prendre la parole devant tout le monde, quelle fierté.", "J'ai pris la parole en fin de réunion."),
    ], [
        ("Le meuble que j'ai fabriqué tient debout, je suis trop content de moi.", "Le meuble est livré en kit."),
        ("J'ai réussi l'examen du premier coup, je me sens fort.", "L'examen a lieu au mois de juin."),
        ("Mon texte a été publié, je le relis avec fierté.", "Mon texte compte trois pages."),
    ]),
    "shame": dim("Shame / embarrassment", "emotion", ["negative", "self"],
        "Embarrassment, shame, feeling one did something awkward.", [
        ("J'ai honte de ce que j'ai dit hier soir, je n'ose plus le recroiser.", "J'ai parlé avec lui hier soir au bar."),
        ("Quel malaise, j'ai fait une blague complètement déplacée.", "J'ai raconté une blague pendant le dîner."),
        ("Je me sens ridicule d'avoir autant insisté.", "J'ai insisté pour avoir une réponse."),
        ("Je voudrais disparaître quand je repense à cette scène.", "Je repense à cette scène du film."),
    ], [
        ("J'étais gêné de ne pas reconnaître son prénom.", "Je ne me souvenais pas de son prénom."),
        ("Après la soirée j'ai eu l'impression d'avoir été gênant toute la nuit.", "Après la soirée je suis rentré en taxi."),
        ("J'ai rougi jusqu'aux oreilles en tombant devant tout le monde.", "Je suis tombé sur le trottoir mouillé."),
    ]),
    "guilt": dim("Guilt", "emotion", ["negative", "self"],
        "Feeling one has wronged someone or failed a duty.", [
        ("Je culpabilise de ne pas avoir appelé ma grand-mère depuis un mois.", "Je n'ai pas appelé ma grand-mère depuis un mois."),
        ("Je m'en veux de l'avoir laissé seul ce soir-là.", "Il est resté seul ce soir-là."),
        ("J'ai fait la sieste au lieu de bosser et je me sens coupable.", "J'ai fait la sieste après le déjeuner."),
        ("Je n'aurais pas dû lui parler comme ça, ça me pèse.", "Je lui ai parlé au téléphone ce matin."),
    ], [
        ("Je me sens mal d'avoir oublié son anniversaire.", "Son anniversaire était mardi."),
        ("J'ai annulé encore une fois et je m'en veux.", "J'ai annulé le rendez-vous de jeudi."),
        ("Je culpabilise de dépenser autant ce mois-ci.", "J'ai dépensé plus ce mois-ci."),
    ]),
    "loneliness": dim("Loneliness", "emotion", ["negative", "relation"],
        "Feeling alone, missing closeness.", [
        ("Ce soir je me sens seul, personne à qui parler.", "Ce soir je suis à la maison, je lis."),
        ("Tout le monde est parti en vacances, je me sens un peu abandonné.", "Tout le monde est parti en vacances en août."),
        ("J'aimerais tellement que quelqu'un me prenne dans ses bras.", "J'ai rangé les bras du fauteuil."),
        ("En rentrant seul après la fête, j'ai eu un vrai coup de solitude.", "En rentrant après la fête j'ai pris le métro."),
    ], [
        ("Le dimanche est long quand on n'a personne avec qui le partager.", "Le dimanche je fais le marché."),
        ("Mes amis me manquent, je me sens isolé ici.", "Mes amis habitent dans une autre ville."),
        ("Personne n'a pensé à moi aujourd'hui.", "Personne n'est venu au bureau aujourd'hui."),
    ]),
    "hope": dim("Hope", "emotion", ["positive", "time"],
        "Hopeful expectation that things will get better.", [
        ("J'ai bon espoir que ça s'arrange entre nous.", "On doit se voir pour en parler."),
        ("Je sens que les choses vont enfin tourner dans le bon sens.", "Les choses suivent leur cours."),
        ("Avec ce nouveau traitement, j'y crois de nouveau.", "Le nouveau traitement commence lundi."),
        ("Peut-être que cette fois sera la bonne, j'ai envie d'y croire.", "C'est la troisième candidature cette année."),
    ], [
        ("Le printemps arrive et avec lui l'espoir d'un nouveau départ.", "Le printemps arrive dans trois semaines."),
        ("Je garde espoir pour le poste, l'entretien s'est bien passé.", "L'entretien pour le poste a duré une heure."),
        ("J'espère sincèrement que ça va aller mieux pour lui.", "Il commence un nouveau travail."),
    ]),
    "nostalgia": dim("Nostalgia", "emotion", ["time", "memory"],
        "Bittersweet longing for the past.", [
        ("Cette chanson me ramène à nos étés à la mer, ça me serre le cœur.", "Cette chanson passait à la radio cet été."),
        ("Je regrette un peu l'époque où on vivait tous en coloc.", "On vivait en colocation à quatre."),
        ("En passant devant mon ancienne école j'ai eu un pincement de nostalgie.", "Je suis passé devant mon ancienne école."),
        ("Ces photos de vacances me rendent tout nostalgique.", "J'ai imprimé les photos de vacances."),
    ], [
        ("L'odeur du gâteau m'a rappelé les dimanches chez ma grand-mère, quelle douceur perdue.", "J'ai fait un gâteau pour dimanche."),
        ("Comme c'était bien, ces années de fac, ça me manque.", "Les années de fac ont duré cinq ans."),
        ("En revoyant la vieille maison, j'ai eu le mal du passé.", "La vieille maison a été vendue."),
    ]),
    "relief": dim("Relief", "emotion", ["positive", "affect"],
        "Relief after a worry or a burden goes away.", [
        ("Ouf, les résultats sont bons, je respire enfin.", "Les résultats sont arrivés ce matin."),
        ("Le dossier est rendu, quel soulagement.", "Le dossier est rendu au service."),
        ("Il est bien arrivé, je peux enfin dormir tranquille.", "Il est arrivé à vingt-deux heures."),
        ("Finalement ce n'était rien de grave, je suis soulagé.", "Le médecin a fait une radio."),
    ], [
        ("L'appart est loué, un poids en moins sur mes épaules.", "L'appart est loué à partir de mars."),
        ("La dispute est réglée, ça me libère.", "La réunion est terminée à midi."),
        ("Le train est finalement parti, soulagement général.", "Le train est parti à l'heure."),
    ]),
    "enthusiasm": dim("Enthusiasm / excitement", "emotion", ["positive", "energy"],
        "Excitement and eagerness, can't wait.", [
        ("Trop hâte de partir en voyage, je ne tiens plus en place !", "Le voyage est prévu pour la semaine prochaine."),
        ("Ce nouveau projet m'excite à fond, j'ai plein d'idées.", "Ce nouveau projet commence en janvier."),
        ("J'ai trop envie de leur montrer ce que j'ai fait !", "Je vais leur montrer ce que j'ai fait."),
        ("Demain c'est le festival, je suis surexcité.", "Demain c'est le festival, il ouvre à midi."),
    ], [
        ("Énorme nouvelle, on part vivre à Lisbonne, je saute partout !", "On part vivre à Lisbonne en septembre."),
        ("Je suis à fond sur ce livre, je le dévore.", "Je lis ce livre le soir."),
        ("Vivement samedi, ça va être une soirée de folie !", "Samedi il y a une soirée chez Léo."),
    ]),
    "affection": dim("Affection / tenderness", "emotion", ["positive", "relation"],
        "Warmth and tenderness toward someone.", [
        ("Je l'adore, elle est tellement drôle et attentionnée.", "Elle travaille dans le même bâtiment."),
        ("Mon petit frère m'a fait un câlin, trop mignon.", "Mon petit frère est passé à la maison."),
        ("J'ai tellement de tendresse pour mon grand-père.", "Mon grand-père a quatre-vingt-dix ans."),
        ("Ça me touche à quel point il prend soin de moi.", "Il m'a apporté des courses."),
    ], [
        ("Elle est trop chou quand elle rit comme ça.", "Elle rit souvent pendant les réunions."),
        ("Je serre fort mon neveu, je l'aime tellement.", "Mon neveu a six ans."),
        ("Quelle chance d'avoir des amis aussi doux.", "Mes amis habitent près d'ici."),
    ]),
    "boredom": dim("Boredom", "emotion", ["negative", "energy"],
        "Boredom, emptiness, nothing seems interesting.", [
        ("Je m'ennuie à mourir, les heures ne passent pas.", "Les heures passent vite au bureau."),
        ("Rien ne m'intéresse aujourd'hui, je traîne sur mon téléphone.", "Je regarde mon téléphone dans le métro."),
        ("Encore une réunion interminable, je bâille sans arrêt.", "La réunion a duré deux heures."),
        ("Le dimanche s'étire, je ne sais pas quoi faire de moi.", "Le dimanche je vais au marché."),
    ], [
        ("Ce film est d'un ennui, j'ai décroché au bout de dix minutes.", "Ce film dure deux heures."),
        ("Journée morne, tout me paraît fade.", "Journée de travail classique."),
        ("Je tourne en rond dans l'appart, je m'ennuie.", "Je fais le tour de l'appart pour ranger."),
    ]),
    # ---- self / cognition ----------------------------------------------------
    "meaning": dim("Meaning / values", "cognition", ["existential", "reflection"],
        "Questions of meaning, values, what matters in life.", [
        ("Je me demande ce qui compte vraiment pour moi dans la vie.", "Je me demande ce que je vais manger ce soir."),
        ("Est-ce que ce travail a du sens, ou je fais juste tourner la machine ?", "Ce travail consiste à saisir des commandes."),
        ("Au fond, ce que je veux c'est vivre en accord avec mes valeurs.", "Au fond, ce que je veux c'est un nouveau vélo."),
        ("À quoi bon courir après tout ça si je m'oublie ?", "Je cours trois fois par semaine."),
    ], [
        ("La mort de mon oncle me fait réfléchir à ce que je fais de ma vie.", "Mon oncle habite à Lyon."),
        ("Quelle vie je veux vraiment mener ? Celle-ci me ressemble-t-elle ?", "Je mène le projet depuis mars."),
        ("Ce qui me donne du sens, c'est d'aider les autres.", "Ce qui me prend du temps, c'est la route."),
    ]),
    "humor": dim("Humour / playfulness", "writing", ["tone", "positive"],
        "Jokes, irony, playful self-mockery in the writing.", [
        ("J'ai tenté une omelette artistique, Picasso serait jaloux haha.", "J'ai fait une omelette ce midi."),
        ("Mon vélo et moi avons eu une discussion franche avec le trottoir, il a gagné.", "Je suis tombé de vélo sur le trottoir."),
        ("Bref, ma vie est un sketch, je vous tiens au courant de la suite lol.", "Je vous tiendrai au courant de la suite."),
        ("Avec ma nouvelle coupe je ressemble à un hérisson très fier de lui.", "Je suis allé chez le coiffeur samedi."),
    ], [
        ("Pour info, je suis officiellement le roi des siestes de trois heures mdr.", "J'ai fait une sieste de trois heures."),
        ("Le chat a décidé que mon clavier était son lit, je suis donc au chômage technique.", "Le chat dort sur mon clavier."),
        ("J'ai couru dix bornes, mes jambes ont démissionné sans préavis.", "J'ai couru dix kilomètres ce matin."),
    ]),
    "self_worth": dim("Need for validation", "self", ["self", "relation"],
        "Seeking others' approval or recognition to feel okay.", [
        ("J'ai besoin que mon chef approuve chaque décision pour être tranquille.", "Mon chef a approuvé la décision ce matin."),
        ("Je guette les réactions des autres pour savoir si je suis à la hauteur.", "J'ai lu les réactions des autres au message."),
        ("S'il ne me félicite pas, j'ai l'impression d'avoir tout raté.", "Il ne m'a pas encore répondu."),
        ("Je ne me sens bien que si les autres me trouvent intéressant.", "Je trouve ce livre intéressant."),
    ], [
        ("J'attends qu'elle me dise que c'est bien pour y croire moi-même.", "J'attends qu'elle me renvoie le document."),
        ("Je me sens nul tant que personne ne like mon post.", "J'ai publié un post ce matin."),
        ("Il me faut l'avis de tout le monde avant d'oser publier.", "Il me faut des gants pour le jardin."),
    ]),
    "self_care": dim("Self-care", "self", ["self", "positive"],
        "Taking care of oneself, giving oneself rest or pleasure on purpose.", [
        ("Ce soir je me fais du bien : bain chaud, bon livre, et au lit tôt.", "Ce soir je prends un bain et je me couche."),
        ("J'ai décidé de ralentir et de prendre soin de moi cette semaine.", "J'ai décidé de changer d'opérateur cette semaine."),
        ("Je m'offre un massage, juste pour moi.", "J'ai un rendez-vous chez le kiné."),
        ("J'écoute mon corps et je me repose au lieu de forcer.", "Je me repose le dimanche."),
    ], [
        ("Une longue balade seul en forêt pour me recentrer.", "Une balade en forêt pour ramasser du bois."),
        ("Je me prépare un bon plat réconfortant, je le mérite.", "Je prépare un plat pour la semaine."),
        ("Je coupe mon téléphone pour m'accorder une vraie pause.", "Je coupe mon téléphone pendant le film."),
    ]),
    "decision": dim("Deliberation / weighing options", "cognition", ["uncertainty", "agency"],
        "Weighing options before choosing: either this or that.", [
        ("Soit je sors ce soir, soit je reste me reposer pour la rando demain.", "Ce soir je sors, demain je fais une rando."),
        ("D'un côté ce poste paie mieux, de l'autre je perdrais ma liberté.", "Ce poste paie mieux que le précédent."),
        ("Est-ce que je pars vivre à Lisbonne ou est-ce que je reste ici ?", "Je pars vivre à Lisbonne le mois prochain."),
        ("Je pèse le pour et le contre de déménager.", "Je déménage dans deux semaines."),
    ], [
        ("Option un : je repeins la chambre ; option deux : j'attends encore.", "J'ai repeint la chambre samedi."),
        ("J'hésite entre le train et la voiture, chacun a ses avantages.", "Je prends le train de huit heures."),
        ("Accepter ou refuser l'invitation, je n'arrive pas à choisir.", "J'ai accepté l'invitation pour samedi."),
    ]),
    # ---- writing mode ----------------------------------------------------------
    "list_notes": dim("Notes / lists ↔ prose", "writing", ["mode", "format"],
        "Terse notes and lists (1) versus flowing sentences (0).", [
        ("- courses\n- appeler banque\n- finir rapport", "Il faut que je fasse les courses, que j'appelle la banque et que je finisse ce rapport."),
        ("Lundi : dentiste. Mardi : piscine. Mercredi : mails.", "Lundi je vais chez le dentiste, puis mardi à la piscine, et mercredi je rattrape mes mails."),
        ("Lait, œufs, farine, beurre.", "Je dois racheter du lait, des œufs, de la farine et un peu de beurre."),
        ("Bug login. Bug upload. Voir logs.", "J'ai deux bugs, un sur la connexion et un sur l'envoi, je vais regarder les logs."),
    ], [
        ("Photosynthèse : lumière, eau, sucre.", "La photosynthèse transforme la lumière et l'eau en sucre."),
        ("TODO : relire chap 2 ; envoyer plan ; caler rdv.", "Il me reste à relire le chapitre deux, à envoyer le plan et à caler un rendez-vous."),
        ("Vélo 60 km. Pluie. Crevaison.", "J'ai fait soixante kilomètres à vélo sous la pluie et j'ai crevé."),
    ], kind="bipolar"),
    "audience": dim("Addressing readers", "writing", ["mode", "social"],
        "Writing to an audience: 'vous', news for friends, calls to readers.", [
        ("Petites nouvelles pour vous tous : je suis bien arrivé à Lisbonne !", "Je suis bien arrivé à Lisbonne."),
        ("N'hésitez pas à me dire ce que vous en pensez en commentaire !", "Je ne sais pas ce que j'en pense."),
        ("Je vous raconte ma journée de fou, accrochez-vous.", "Ma journée a été très chargée."),
        ("Des bisous à tous, à bientôt pour la suite !", "La suite demain."),
    ], [
        ("Vous allez rire, mais j'ai encore perdu mes clés.", "J'ai encore perdu mes clés."),
        ("Je vous mets une photo du coucher de soleil, regardez-moi ça.", "Il y avait un beau coucher de soleil."),
        ("Pour ceux qui se demandaient, oui le déménagement est fini !", "Le déménagement est fini."),
    ]),
    "dialogue": dim("Reported speech", "writing", ["mode", "relation"],
        "Reporting what people said, quotes and exchanges.", [
        ("Il m'a dit : « je pense que tu devrais y aller », et je lui ai répondu que j'hésitais.", "Il pense que je devrais y aller, j'hésite."),
        ("Ma mère m'a lancé « tu manges assez au moins ? » en rigolant.", "Ma mère s'inquiète de ce que je mange."),
        ("« On décale au bar ? » propose Sam, et tout le monde suit.", "On est allés au bar ensuite."),
        ("Elle m'a demandé si ça allait, j'ai dit que oui, elle a insisté.", "Ça allait à peu près."),
    ], [
        ("Le boulanger m'a dit : « revenez demain, il n'y en a plus ».", "Il n'y avait plus de pain à la boulangerie."),
        ("Paul me dit « plus jamais un mardi » et on rigole.", "On a rigolé avec Paul le lendemain."),
        ("Je lui ai demandé l'heure du train, il m'a répondu « dix-huit heures pile ! ».", "Le train partait à dix-huit heures."),
    ]),
    "abstract_ideas": dim("Theory / ideas", "cognition", ["intellectual", "reading"],
        "Working through concepts, authors and theories.", [
        ("Chez Spinoza, la joie est le passage à une perfection plus grande.", "Chez Paul, on a dîné dans le jardin avec ses voisins."),
        ("Le concept d'habitus chez Bourdieu explique la reproduction des goûts.", "Les goûts de mes amis sont très différents des miens."),
        ("Si la croissance ralentit, la redistribution devient un jeu à somme nulle : hypothèse intéressante.", "La boulangerie baisse ses prix le samedi."),
        ("Selon Kant, agir moralement c'est agir par devoir et non par inclination.", "Le rendez-vous s'est déroulé dans un café."),
    ], [
        ("La théorie de l'évolution explique la diversité du vivant par la sélection.", "La culture des tomates demande beaucoup d'eau."),
        ("Descartes distingue la pensée et l'étendue.", "Je distingue mal les deux couleurs de la peinture."),
        ("Un modèle de données doit rendre explicites les invariants du domaine.", "Le modèle de vélo que je veux est en rupture."),
    ]),
    # ---- relation ---------------------------------------------------------------
    "romance": dim("Love / romance", "relation", ["relation", "intimacy"],
        "Crushes, dating, love, romantic relationships.", [
        ("Je crois que je suis en train de tomber amoureux d'elle.", "Je crois qu'elle travaille dans le quartier."),
        ("Notre premier rendez-vous était magique, on a parlé jusqu'à l'aube.", "Notre premier rendez-vous client a eu lieu à l'aube."),
        ("Depuis la rupture je pense encore à lui tous les soirs.", "Depuis le déménagement je passe devant chez lui le soir."),
        ("J'ai envie de lui écrire pour lui dire qu'il me plaît.", "J'ai envie de lui écrire pour le remercier du livre."),
    ], [
        ("On s'est embrassés sous la pluie en sortant du bar.", "On s'est abrités de la pluie en sortant du bar."),
        ("Mon crush m'a répondu, j'ai le cœur qui bat.", "Mon collègue m'a répondu sur le planning."),
        ("Je me demande si on va se remettre ensemble.", "Je me demande si on va se revoir au séminaire."),
    ]),
    "family": dim("Family", "relation", ["topic", "relation"],
        "Parents, siblings, grandparents, family life.", [
        ("Déjeuner chez mes parents, mon père a encore parlé politique.", "Déjeuner avec des collègues, on a parlé politique."),
        ("Mon grand-père m'a raconté sa jeunesse à la ferme.", "Le guide m'a raconté l'histoire du village."),
        ("Ma sœur passe le week-end à la maison avec ses enfants.", "Une amie passe le week-end à la maison."),
        ("Ma mère m'a appelé pour savoir si je mangeais bien.", "La banque m'a appelé pour un rendez-vous."),
    ], [
        ("Mon frère m'a aidé à monter les meubles.", "Un voisin m'a aidé à monter les meubles."),
        ("Repas de famille dimanche, on était quinze autour de la table.", "Repas d'équipe vendredi, on était quinze autour de la table."),
        ("J'ai lu la lettre de mon père, elle m'a ému.", "J'ai lu le journal du matin au café."),
    ]),
    "friends_social": dim("Friends / going out", "relation", ["topic", "social"],
        "Friends, parties, bars, evenings out.", [
        ("Grosse terrasse avec les copains, on était quinze à la fin.", "Grosse réunion au bureau, on était quinze à la fin."),
        ("Soirée chez Léo, on a dansé jusqu'à trois heures.", "Soirée à la maison, j'ai travaillé jusqu'à trois heures."),
        ("On décale au bar avec la bande pour finir la soirée.", "Je décale au lendemain pour finir le dossier."),
        ("Apéro avec mes potes au bord du canal.", "Promenade seul au bord du canal."),
    ], [
        ("Les copains sont venus fêter mon retour, quelle soirée.", "Le livreur est venu déposer le colis ce soir."),
        ("On a fini la soirée chez Sam.", "On a fini la réunion chez le client."),
        ("Karaoké avec les copains, on chantait à fond.", "Cours de chant ce soir, on travaillait la voix."),
    ]),
    "work": dim("Work / job", "agency", ["topic", "work"],
        "Job, colleagues, office, professional tasks.", [
        ("Premier jour au bureau, mon manager m'a présenté l'équipe.", "Premier jour de vacances, mon ami m'a présenté la ville."),
        ("Réunion tendue avec mon boss sur les priorités du sprint.", "Discussion tendue avec mon frère sur les vacances."),
        ("J'ai livré la nouvelle feature en production.", "J'ai livré le colis chez la voisine."),
        ("Mon contrat est signé, je commence lundi dans la boîte.", "Mon bail est signé, j'emménage lundi."),
    ], [
        ("Les collègues m'ont demandé de revoir le planning du trimestre.", "Les amis m'ont demandé de revoir le film."),
        ("Entretien d'embauche ce matin, ça s'est bien passé.", "Rendez-vous chez le dentiste ce matin, ça s'est bien passé."),
        ("Je dois dire à mon manager que je serai en arrêt.", "Je dois dire à ma mère que je serai en retard."),
    ]),
    # ---- topics / life ----------------------------------------------------------
    "sport": dim("Sport / physical activity", "body", ["topic", "body"],
        "Running, cycling, training, physical effort.", [
        ("Sortie vélo de cent kilomètres ce matin, les jambes ont tenu.", "Sortie en voiture de cent kilomètres ce matin."),
        ("J'ai couru dix kilomètres au bord de la Seine.", "J'ai marché jusqu'au métro au bord de la Seine."),
        ("Séance de renforcement : gainage, pompes, squats.", "Séance de travail : mails, appels, réunion."),
        ("Je prépare un marathon, il me faut des sorties longues.", "Je prépare le dossier, il me faut des documents."),
    ], [
        ("Tennis à midi avec les collègues, j'adore.", "Déjeuner à midi avec les collègues."),
        ("On a nagé deux kilomètres à la piscine.", "On a discuté deux heures au café."),
        ("Petite séance d'escalade en salle.", "Petite séance de cinéma en salle."),
    ]),
    "food": dim("Food / cooking", "body", ["topic", "pleasure"],
        "Meals, cooking, recipes, restaurants.", [
        ("J'ai fait un risotto aux champignons, crémeux à souhait.", "J'ai fait des courses au supermarché en rentrant."),
        ("Bœuf bourguignon au bistrot, un régal.", "Rendez-vous au bistrot à midi."),
        ("Ce soir je teste une recette de curry de lentilles.", "Ce soir je teste une nouvelle application."),
        ("Ma tante nous a préparé un festin pour le repas.", "Ma tante nous a expliqué la route."),
    ], [
        ("Super resto thaï, un curry vert parfait.", "Super exposition, une salle sur la peinture thaïe."),
        ("J'ai cuisiné une paella pour dix personnes.", "J'ai organisé une réunion pour dix personnes."),
        ("Petit déjeuner : pain, beurre et confiture maison.", "Petit trajet : bus, métro et marche."),
    ]),
    "travel_nature": dim("Travel / outdoors", "perception", ["topic", "place"],
        "Trips, landscapes, nature, being outdoors.", [
        ("La mer était turquoise et on a nagé jusqu'aux rochers.", "La piscine était fermée et on est rentrés."),
        ("On a traversé les vignes sur de petites routes de campagne.", "On a traversé le centre commercial jusqu'au parking."),
        ("Nuit sous la tente au bord du lac, sous les étoiles.", "Nuit à l'hôtel à côté de la gare."),
        ("La lumière du matin sur les collines et les oliviers.", "La lumière du bureau qui grésille au plafond."),
    ], [
        ("Randonnée en montagne, vue incroyable sur la vallée.", "Réunion en visio, vue sur mes collègues."),
        ("On a pris le ferry pour l'île au coucher du soleil.", "On a pris le bus pour traverser la ville à l'heure de pointe."),
        ("Petite baignade dans le torrent au milieu des sapins.", "Petite pause dans la cuisine au milieu de l'après-midi."),
    ]),
    "health": dim("Health / illness", "body", ["topic", "body"],
        "Illness, pain, doctors, treatments, sleep problems.", [
        ("Ma grippe s'est aggravée, j'ai de la fièvre.", "Mon rendez-vous s'est transformé en déjeuner."),
        ("Rendez-vous chez le cardiologue pour des examens.", "Rendez-vous chez le notaire pour la signature."),
        ("J'ai une migraine terrible, la lumière me fait mal.", "J'ai une lampe neuve, la lumière est blanche."),
        ("Je dors mal depuis une semaine, je me réveille à quatre heures.", "Je travaille tard depuis une semaine."),
    ], [
        ("Le médecin m'a prescrit des antibiotiques pour dix jours.", "Le libraire m'a conseillé un roman pour l'été."),
        ("J'ai mal au dos depuis le déménagement.", "J'ai du travail depuis le déménagement."),
        ("Nausées toute la nuit, sûrement le poisson.", "Musique toute la nuit chez les voisins."),
    ]),
    "money": dim("Money / budget", "agency", ["topic", "worry"],
        "Money, budget, rent, expenses, income.", [
        ("Je dois faire attention à mon budget ce mois-ci, le loyer a augmenté.", "Je dois faire attention à la route ce soir, il a neigé."),
        ("Je m'inquiète pour l'argent, je compte chaque dépense.", "Je m'intéresse au jardinage, je compte les plants."),
        ("La prime est tombée, ça va renflouer le compte.", "La pluie est tombée, ça va remplir le réservoir."),
        ("Prendre un colocataire me permettrait de payer le loyer.", "Repeindre l'appart me permettrait de le rendre plus clair."),
    ], [
        ("Les impôts sont tombés, ça fait mal.", "Les feuilles sont tombées, ça fait joli."),
        ("Je n'ai plus beaucoup d'économies avant le prochain salaire.", "Je n'ai plus beaucoup de pages avant la fin du livre."),
        ("Ce restaurant était hors de prix.", "Ce restaurant était plein à craquer."),
    ]),
    "politics": dim("Politics / society", "cognition", ["topic", "society"],
        "Elections, parties, public debate, social issues.", [
        ("Les sondages donnent le parti au pouvoir en net recul.", "Les prévisions mettent la pluie en tête pour le week-end."),
        ("Le gouvernement veut réformer l'assurance chômage.", "Le club veut réformer son règlement intérieur."),
        ("Le débat sur les retraites révèle une fracture générationnelle.", "Le débat sur le film révèle des goûts différents."),
        ("Elle veut se présenter aux municipales.", "Elle veut devenir chef de cuisine."),
    ], [
        ("La polémique sur le discours du ministre agite l'opposition.", "La sortie de la BD agite tous les fans."),
        ("On a tracté sur le marché pour la campagne.", "On a distribué des flyers sur le marché pour la fête de quartier."),
        ("Les inégalités de revenus se creusent depuis des décennies.", "Les fissures de la façade se creusent depuis des décennies."),
    ]),
    "tech": dim("Tech / code", "cognition", ["topic", "work"],
        "Programming, software, data systems, the platform.", [
        ("J'ai refactoré le code et nettoyé les routes de l'API.", "J'ai rangé la cave et nettoyé les étagères."),
        ("Le bug venait d'une boucle mal indexée en Python.", "La panne venait d'un fusible mal vissé au garage."),
        ("Les requêtes SQL étaient lentes, j'ai ajouté un index.", "Les coureurs étaient lents, j'ai ralenti le rythme."),
        ("J'ai déployé la nouvelle version de l'app mobile.", "J'ai repeint la nouvelle chambre de l'appart."),
    ], [
        ("Le fichier CSV est chargé dans un dataframe pandas.", "Le grenier stocke des cartons qu'on descend à Noël."),
        ("Petit bouton pour confirmer que le formulaire est envoyé.", "Petit mot pour dire que le colis est bien arrivé."),
        ("Le profiler m'a aidé à trouver la fonction lente.", "Le plombier m'a aidé à trouver la fuite d'eau."),
    ]),
    "sleep": dim("Sleep / rest", "body", ["body", "energy"],
        "Sleep, naps, tiredness from a short night, rest.", [
        ("Longue sieste après le déjeuner, je me suis réveillé tout groggy.", "Longue réunion après le déjeuner, j'en suis sorti tout groggy."),
        ("Couché tôt, quelle nuit réparatrice.", "Arrivé tard, quel trajet interminable."),
        ("Nuit blanche, je n'ai pas fermé l'œil.", "Nuit de garde, je n'ai pas quitté l'hôpital."),
        ("Je traîne au lit le matin pour récupérer.", "Je traîne au café le matin pour lire."),
    ], [
        ("Quatre heures de sommeil, je suis complètement dans le brouillard.", "Quatre heures de route, je suis arrivé."),
        ("Je me couche tôt ce soir pour être en forme.", "Je pars tôt ce soir pour être à l'heure."),
        ("Réveillé par le voisin à trois heures, impossible de me rendormir.", "Appelé par un ami à trois heures, impossible de refuser."),
    ]),
}
