"""Round-2 candidate dimensions: synthetic French minimal pairs, no private text.

Same conventions as dimension_candidate_seeds: each pair shares its situation,
only the quality differs; `build` pairs define the axis, `validation` pairs
(other topics) test it. Bipolar pairs are (pole A, pole B). Sentences use a
casual journal register, closer to the traces than the round-1 seeds.
"""

from dimension_candidate_seeds import CANDIDATES, dimension

ROUND2 = {
    "relational": dimension("Relational focus", "Relation", [
        ("Avec Paul on a parlé longtemps, je sens qu'on se rapproche vraiment ces temps-ci.", "J'ai parlé longtemps au téléphone pour régler le contrat."),
        ("Ma sœur m'a raconté sa semaine, elle avait l'air fière et ça m'a touché.", "J'ai raconté ma semaine dans un mail au service client."),
        ("Le dîner chez Léa, c'était bien de retrouver la bande, on rigole toujours autant ensemble.", "Le dîner, c'était une soupe et du pain, vite avalés."),
        ("Je me demande ce que mon père pense vraiment de mes choix, on n'en parle jamais.", "Je me demande ce que coûte vraiment ce choix d'abonnement."),
        ("Julie m'a soutenu toute la journée, je ne sais pas ce que je ferais sans elle.", "La rampe m'a soutenu toute la montée, sans elle je glissais."),
    ], [
        ("Antoine est passé, on a refait le monde jusqu'à minuit, il me manquait.", "Je suis passé à la poste, puis j'ai rangé jusqu'à minuit."),
        ("Mon frère et moi on s'est enfin expliqués, ça va mieux entre nous.", "Le fichier et le serveur se synchronisent enfin, ça va mieux."),
        ("J'ai vu Clara, elle traverse une période dure, je veux être là pour elle.", "J'ai vu un documentaire, il traite d'une période dure."),
        ("Les collègues m'ont accueilli avec gentillesse, je me sens déjà dans l'équipe.", "Le bureau est grand et lumineux, je me sens déjà installé."),
    ]),
    "past": dimension("Past / memory", "Time", [
        ("Ça me rappelle les étés chez ma grand-mère, quand on mangeait des figues sous l'arbre.", "Aujourd'hui je mange des figues sous l'arbre du jardin."),
        ("Quand j'avais quinze ans je rêvais déjà de partir vivre au bord de la mer.", "En ce moment je vis au bord de la mer pour le travail."),
        ("Je repense à nos années de fac, à quel point tout semblait possible à l'époque.", "Cette année à la fac, les cours commencent à neuf heures."),
        ("Il y a dix ans, à la même période, je venais de déménager et je ne connaissais personne.", "Cette semaine je déménage et je cherche des cartons."),
        ("Mon père m'emmenait pêcher le dimanche, je revois encore sa vieille casquette.", "Le dimanche je vais pêcher avec une casquette neuve."),
    ], [
        ("En retrouvant ces photos, je revois toute mon enfance dans cette maison.", "En triant ces photos, je les range par dossier."),
        ("Autrefois on se retrouvait tous chez Marc le vendredi, c'était notre rituel.", "Ce vendredi on se retrouve chez Marc à vingt heures."),
        ("Je me souviens de mon premier jour de travail, j'avais tellement peur.", "C'est mon premier jour de travail, je commence à neuf heures."),
        ("À l'époque du lycée, je passais mes soirées à écrire des poèmes.", "Ce soir je passe la soirée à écrire un rapport."),
    ]),
    "future": dimension("Future / projection", "Time", [
        ("Dans quelques années j'aimerais avoir une maison à la campagne et un atelier.", "J'ai une maison à la campagne avec un atelier."),
        ("J'imagine déjà ce que ce sera quand le projet sera lancé et que des gens l'utiliseront.", "Le projet est lancé et quelques personnes l'utilisent."),
        ("Un jour je partirai faire le tour de l'Amérique du Sud à vélo, c'est sûr.", "Je fais du vélo en Amérique du Sud ce mois-ci."),
        ("Je me vois bien enseigner plus tard, transmettre ce que j'ai appris.", "J'enseigne le mardi et je transmets ce que je sais."),
        ("L'an prochain, si tout va bien, on aura peut-être un enfant.", "On a un enfant de deux ans qui va à la crèche."),
    ], [
        ("J'espère que d'ici l'été je serai enfin sorti de cette période.", "Cet été je suis sorti tous les soirs."),
        ("Quand j'aurai fini la thèse, je voudrais prendre six mois pour voyager.", "J'ai fini la thèse et je voyage depuis six mois."),
        ("À terme j'aimerais que cette association devienne mon vrai métier.", "Cette association est mon métier depuis trois ans."),
        ("Je rêve du jour où on vivra tous ensemble dans une grande maison.", "On vit tous ensemble dans une grande maison."),
    ]),
    "time_orientation": dimension("Past ↔ future", "Time", [
        ("Je repense à mes années à Lyon, à tout ce que j'y ai vécu.", "J'imagine mes années à Lyon, tout ce que je vais y vivre."),
        ("Ce qu'on a construit ensemble pendant ces dix ans me revient en mémoire.", "Ce qu'on va construire ensemble ces dix prochaines années m'enthousiasme."),
        ("Je me souviens de mon premier concert, j'étais tellement nerveux.", "Je me prépare à mon premier concert, je serai sûrement nerveux."),
        ("Enfant, je voulais devenir architecte et je dessinais des villes.", "Plus tard, je veux devenir architecte et dessiner des villes."),
        ("L'été dernier au bord du lac reste un de mes plus beaux souvenirs.", "L'été prochain au bord du lac sera, j'espère, inoubliable."),
    ], [
        ("Nos dimanches chez mes grands-parents me manquent.", "Nos futurs dimanches à la campagne me font rêver."),
        ("À l'époque j'écrivais tous les soirs, c'était une autre vie.", "Bientôt j'écrirai tous les soirs, ce sera une autre vie."),
        ("J'ai longtemps regretté d'avoir quitté ce travail.", "Je vais bientôt quitter ce travail pour autre chose."),
        ("Je revois encore la maison où j'ai grandi.", "Je vois déjà la maison où nos enfants grandiront."),
    ], kind="bipolar"),
    "narrative": dimension("Narrative ↔ reflective", "Mode", [
        ("Le matin on est partis tôt, on a pris le train, puis on a marché jusqu'au lac où on a pique-niqué.", "Ces sorties au lac me font du bien parce qu'elles m'obligent à ralentir."),
        ("Je suis arrivé au bureau, Marc m'a présenté l'équipe, ensuite on a déjeuné et l'après-midi j'ai installé mon poste.", "Ce nouveau travail me pose la question de ce que j'attends vraiment d'une équipe."),
        ("Hier soir on est allés au bar, puis chez Léo, et on est rentrés à trois heures en taxi.", "Je me demande pourquoi ces soirées me laissent souvent un vide le lendemain."),
        ("On a roulé quatre-vingts kilomètres, crevé deux fois, et fini sous l'orage au camping.", "Le vélo me montre que la fatigue physique calme mes pensées."),
        ("Elle m'a appelé, je suis descendu, on a pris un café et elle m'a annoncé la nouvelle.", "Sa nouvelle m'a fait réaliser combien je tiens à notre amitié."),
    ], [
        ("On a visité le musée, mangé une crêpe, puis on a repris le bus vers la gare.", "Les musées me rappellent que j'ai besoin de beauté dans ma vie."),
        ("Je me suis levé, j'ai couru, puis j'ai écrit deux heures avant de déjeuner avec Paul.", "Courir avant d'écrire semble rendre mes idées plus claires."),
        ("Au marché j'ai acheté des pêches, croisé Anne, puis on est allées boire un verre.", "Ces rencontres imprévues comptent plus pour moi que les rendez-vous."),
        ("Le médecin m'a examiné, m'a posé trois questions et m'a prescrit des analyses.", "Cette visite chez le médecin m'a fait réfléchir à ma peur de la maladie."),
    ], kind="bipolar"),
    "tension": dimension("Tension / conflict", "Relation", [
        ("On s'est encore disputés avec Tom, il ne m'écoute jamais et ça m'énerve.", "On a encore discuté avec Tom de l'organisation du week-end."),
        ("Je suis tiraillé entre l'envie de partir et la peur de tout lâcher ici.", "Je pars la semaine prochaine et je laisse les clés ici."),
        ("Ma cheffe a critiqué mon travail devant tout le monde, j'ai failli exploser.", "Ma cheffe a présenté mon travail devant tout le monde."),
        ("Avec ma mère c'est toujours le même bras de fer sur les fêtes de Noël.", "Avec ma mère on a parlé des fêtes de Noël."),
        ("Une partie de moi veut dire oui, l'autre refuse, je n'arrive pas à trancher.", "J'ai répondu oui à l'invitation pour samedi."),
    ], [
        ("Le ton est monté avec le voisin à cause du bruit, on ne se parle plus.", "Le voisin est passé pour parler du bruit des travaux."),
        ("Je lui en veux d'avoir annulé encore une fois, ça ne peut pas continuer.", "Il a annulé et on a déplacé le rendez-vous à jeudi."),
        ("Je lutte contre moi-même : je veux me reposer mais je culpabilise de ne rien faire.", "Je me repose aujourd'hui et je ne fais rien de spécial."),
        ("La réunion a tourné au clash entre les deux équipes.", "La réunion a réuni les deux équipes pendant une heure."),
    ]),
    "curiosity": dimension("Curiosity / exploration", "Cognition", [
        ("J'ai découvert ce livre sur les fourmis et je suis fasciné, j'ai envie de tout lire sur le sujet.", "J'ai rangé ce livre sur les fourmis dans la bibliothèque."),
        ("Je me demande comment fonctionne vraiment la mémoire, j'ai envie de creuser ça.", "La mémoire de l'ordinateur est pleine, il faut la vider."),
        ("Cette idée de Simondon m'intrigue, je veux voir jusqu'où on peut la pousser.", "Le livre de Simondon est à rendre à la bibliothèque mardi."),
        ("Trop intéressant ce podcast sur l'histoire des cartes, ça ouvre plein de questions.", "J'ai écouté un podcast pendant le trajet en voiture."),
        ("Je veux comprendre pourquoi ce langage gère la mémoire comme ça, c'est passionnant.", "Ce langage est installé sur la machine du bureau."),
    ], [
        ("En lisant sur les volcans je me suis passionné, j'ai passé la soirée à chercher.", "J'ai lu le panneau sur les volcans à l'entrée du parc."),
        ("J'ai envie d'explorer ce quartier, chaque rue me donne envie d'en savoir plus.", "J'ai traversé ce quartier pour aller au travail."),
        ("Cette théorie m'ouvre des pistes, je me demande si elle s'applique à mon terrain.", "Cette théorie est au programme du deuxième semestre."),
        ("J'ai découvert un nouveau format de données, très malin, j'ai hâte de l'essayer.", "Le format de données est décrit dans la documentation."),
    ]),
    "gratitude_casual": dimension("Gratitude (casual)", "Emotion", [
        ("Trop de chance d'avoir des potes comme ça, merci la vie franchement.", "Mes potes sont venus à la maison samedi soir."),
        ("Heureusement que Julie était là, je lui dois une fière chandelle.", "Julie était là quand je suis arrivé à la gare."),
        ("Je suis tellement reconnaissant que mon frère ait pris le relais sur le projet.", "Mon frère a pris le relais sur le projet en juin."),
        ("Merci à Paul de m'avoir hébergé, sans lui j'étais à la rue.", "Paul m'a hébergé trois nuits dans son salon."),
        ("Quelle chance d'habiter si près du canal, je ne m'en lasse pas.", "J'habite à dix minutes à pied du canal."),
    ], [
        ("Je mesure la chance d'avoir encore mon grand-père, ces moments sont précieux.", "J'ai passé la journée chez mon grand-père."),
        ("Un grand merci au gars du train qui m'a aidé avec mon vélo, trop sympa.", "Un gars du train m'a aidé à ranger mon vélo."),
        ("Je suis touché qu'ils aient tous pensé à moi pour mon anniversaire.", "Ils sont tous venus pour mon anniversaire."),
        ("Franchement reconnaissant pour ce boulot, l'équipe est géniale.", "J'ai commencé ce boulot dans une nouvelle équipe."),
    ]),
}

# Round-1 candidates that were never checked against blind ratings.
REUSED = {name: CANDIDATES[name] for name in ("gratitude", "fatigue", "rumination", "others_minds")}
