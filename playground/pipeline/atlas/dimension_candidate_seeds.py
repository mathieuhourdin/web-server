"""Candidate dimensions: synthetic French minimal pairs, no private examples.

Each pair describes the same situation; only the dimension differs. `build`
pairs define the axis, `validation` pairs (other topics) test it. A bipolar
dimension pairs pole A (first) with pole B (second) instead of a neutral twin.
"""


def dimension(label, family, build, validation, kind="unipolar"):
    return dict(label=label, family=family, kind=kind, build=build, validation=validation)


CANDIDATES = {
    "insight": dimension("Insight", "Cognition", [
        ("Je comprends maintenant que j'évitais ce sujet parce qu'il me faisait peur.", "J'ai évité ce sujet pendant toute la réunion."),
        ("Tout s'éclaire : si je cours le matin, c'est pour ne pas penser au travail.", "Je cours tous les matins avant d'aller au travail."),
        ("En relisant mes notes, je réalise que je dis oui pour être aimé.", "En relisant mes notes, j'ai vu que j'avais dit oui trois fois."),
    ], [
        ("C'est en rangeant le grenier que j'ai compris pourquoi je garde tout : j'ai peur d'oublier.", "J'ai rangé le grenier et gardé les cartons de photos."),
        ("Je mesure enfin que ma colère contre lui venait de ma propre fatigue.", "Je me suis disputé avec lui mardi soir."),
        ("D'un coup j'ai saisi que ce projet ne me plaisait plus depuis des mois.", "Le projet a été présenté à l'équipe en mai."),
    ]),
    "self_view": dimension("Self-compassion ↔ self-criticism", "Self", [
        ("J'ai oublié de rappeler ; c'était une semaine lourde, ce n'est pas grave.", "J'ai encore oublié de rappeler, je suis vraiment incapable de tenir parole."),
        ("J'ai raté l'examen, j'ai fait de mon mieux et je retenterai.", "J'ai raté l'examen, je suis nul, je n'aurais jamais dû essayer."),
        ("Je me suis énervé, c'est humain, je m'excuserai demain.", "Je me suis énervé, je suis insupportable, personne ne devrait me supporter."),
    ], [
        ("Le gâteau a brûlé ; tant pis, j'apprends encore à cuisiner.", "Le gâteau a brûlé, je ne suis même pas capable de suivre une recette."),
        ("Je n'ai pas couru aujourd'hui, mon corps avait besoin de repos.", "Je n'ai pas couru aujourd'hui, je suis paresseux et sans volonté."),
        ("J'ai bafouillé pendant la présentation, c'était ma première fois.", "J'ai bafouillé pendant la présentation, j'ai été ridicule du début à la fin."),
    ], kind="bipolar"),
    "self_criticism": dimension("Self-criticism", "Self", [
        ("J'ai encore oublié de rappeler, je suis vraiment incapable de tenir parole.", "J'ai oublié de rappeler hier soir."),
        ("J'ai raté l'examen, je suis nul, je n'aurais jamais dû essayer.", "J'ai passé l'examen ce matin et le résultat est négatif."),
        ("Je me suis énervé, je suis insupportable, personne ne devrait me supporter.", "Je me suis énervé pendant le dîner."),
    ], [
        ("Le gâteau a brûlé, je ne suis même pas capable de suivre une recette.", "Le gâteau a brûlé dans le four."),
        ("Je n'ai pas couru aujourd'hui, je suis paresseux et sans volonté.", "Je n'ai pas couru aujourd'hui."),
        ("J'ai bafouillé pendant la présentation, j'ai été ridicule du début à la fin.", "J'ai bafouillé au début de la présentation."),
    ]),
    "gratitude": dimension("Gratitude", "Emotion", [
        ("Je suis tellement reconnaissant qu'elle soit venue m'aider hier.", "Elle est venue m'aider hier après-midi."),
        ("Merci à la vie pour ce repas simple avec les enfants, quelle chance.", "Nous avons dîné avec les enfants vers vingt heures."),
        ("Je mesure la chance d'avoir des voisins qui veillent sur la maison.", "Les voisins ont surveillé la maison pendant notre absence."),
    ], [
        ("Je remercie mon ancien professeur : sans lui je n'aurais jamais écrit.", "Mon ancien professeur enseignait le français au lycée."),
        ("Quelle gratitude de pouvoir encore marcher en montagne à mon âge.", "J'ai marché en montagne pendant trois heures."),
        ("Je suis touché qu'il ait pensé à m'appeler pour mon anniversaire.", "Il m'a appelé le jour de mon anniversaire."),
    ]),
    "calm": dimension("Calm", "Emotion", [
        ("Assis au bord de l'eau, je me sentais apaisé, sans rien attendre.", "Je me suis assis au bord de l'eau pendant une heure."),
        ("La maison est silencieuse, je respire lentement et tout est en paix.", "La maison est vide depuis ce matin."),
        ("Je bois mon thé tranquillement, rien ne presse aujourd'hui.", "Je bois un thé avant de partir au bureau."),
    ], [
        ("Sous la pluie fine, je marchais serein, le pas léger.", "J'ai marché sous la pluie jusqu'à la gare."),
        ("Le soir tombe doucement et je me sens enfin détendu.", "Le soir tombe vers dix-huit heures en ce moment."),
        ("Allongé dans l'herbe, mon esprit s'est calmé, plus rien ne m'agitait.", "Je me suis allongé dans l'herbe après le déjeuner."),
    ]),
    "sensory": dimension("Sensory description", "Perception", [
        ("L'odeur de pain chaud et le bruit des volets qu'on ouvre remplissaient la rue.", "La boulangerie ouvre à sept heures dans cette rue."),
        ("Le sable brûlant crissait sous mes pieds, l'air sentait le sel et la crème solaire.", "Nous avons passé l'après-midi à la plage."),
        ("Une lumière orange coulait sur les toits mouillés, et la cloche résonnait au loin.", "Il a plu sur la ville et l'église a sonné six heures."),
    ], [
        ("Le marché bruissait de voix, de tomates luisantes et d'odeurs de coriandre.", "Je suis allé au marché acheter des légumes."),
        ("Le bois craquait dans la cheminée et la laine du pull piquait un peu mon cou.", "Nous avons fait du feu dans la cheminée."),
        ("La neige étouffait chaque son, froide et douce sur mes joues.", "Il a neigé toute la matinée."),
    ]),
    "bodily": dimension("Bodily sensations", "Perception", [
        ("J'avais la gorge serrée et les mains froides en entrant.", "Je suis entré dans la salle à neuf heures."),
        ("Mon ventre se nouait et mes épaules étaient dures comme du bois.", "J'ai attendu mon tour dans le couloir."),
        ("Mon cœur battait vite et mes jambes tremblaient en montant sur scène.", "Je suis monté sur scène après l'entracte."),
    ], [
        ("Une chaleur m'est montée au visage et j'avais les paumes moites.", "Il m'a posé une question devant tout le monde."),
        ("Mes paupières pesaient et ma nuque me tirait à chaque mouvement.", "J'ai travaillé à l'ordinateur toute la journée."),
        ("J'ai senti mon souffle se couper et ma poitrine se serrer.", "J'ai lu le message en sortant du métro."),
    ]),
    "doubt": dimension("Doubt", "Cognition", [
        ("Je ne sais pas si j'ai bien fait, peut-être que j'aurais dû attendre.", "J'ai envoyé la lettre ce matin."),
        ("Est-ce vraiment le bon choix ? Je n'en suis plus sûr du tout.", "J'ai choisi la deuxième offre d'emploi."),
        ("Je doute de tout ce que j'ai écrit hier, rien ne me semble juste.", "J'ai écrit quatre pages hier soir."),
    ], [
        ("Peut-être que je me trompe sur elle, je n'arrive pas à trancher.", "Je l'ai rencontrée au mariage de Paul."),
        ("Je ne suis pas certain que ce déménagement soit une bonne idée.", "Le déménagement est prévu pour le mois d'août."),
        ("J'hésite encore : rester ou partir, je change d'avis chaque heure.", "Je suis resté à la maison tout le week-end."),
    ]),
    "rumination": dimension("Rumination", "Cognition", [
        ("Je repense encore à cette phrase, je n'arrive pas à m'en défaire, encore et encore.", "Il a dit cette phrase pendant le dîner."),
        ("Toute la nuit j'ai rejoué la dispute dans ma tête, sans pouvoir m'arrêter.", "Nous nous sommes disputés avant d'aller dormir."),
        ("Je tourne en boucle autour de cette erreur, je n'arrive à penser à rien d'autre.", "J'ai fait une erreur dans le rapport de lundi."),
    ], [
        ("Depuis trois jours je ressasse son silence, je reviens sans cesse dessus.", "Il n'a pas répondu à mon message depuis trois jours."),
        ("Chaque soir les mêmes pensées reviennent sur ce rendez-vous raté.", "Le rendez-vous a été annulé à la dernière minute."),
        ("Je n'arrête pas de me repasser la scène, comme un disque rayé.", "La scène s'est passée devant la boulangerie."),
    ]),
    "commitment": dimension("Decision / commitment", "Agency", [
        ("À partir de lundi, je ne travaille plus le soir, c'est décidé.", "Je travaille souvent le soir."),
        ("J'ai pris ma décision : je m'inscris au cours de dessin et je m'y tiendrai.", "Le cours de dessin a lieu le jeudi."),
        ("Désormais je me lève à six heures pour écrire, je m'y engage.", "Je me lève vers six heures en semaine."),
    ], [
        ("C'est fini, je quitte ce club à la fin du mois.", "Le club se réunit à la fin du mois."),
        ("Je vais l'appeler demain et lui dire la vérité, quoi qu'il arrive.", "Je l'ai appelé hier soir."),
        ("J'arrête le sucre dès aujourd'hui, ma décision est prise.", "J'ai acheté du sucre au supermarché."),
    ]),
    "fatigue": dimension("Fatigue", "Energy", [
        ("Je n'en peux plus, chaque tâche me demande un effort énorme.", "J'ai fini les tâches prévues aujourd'hui."),
        ("Je suis épuisé, vidé, incapable de faire quoi que ce soit ce soir.", "Je suis rentré à la maison ce soir."),
        ("Mes journées s'enchaînent sans énergie, je me traîne du matin au soir.", "Mes journées commencent à huit heures et finissent à dix-huit."),
    ], [
        ("Je me suis endormi sur le canapé tant j'étais à bout de forces.", "Je me suis assis sur le canapé après le dîner."),
        ("Même lire une page me fatigue, je n'ai plus de ressort.", "J'ai lu une page avant de dormir."),
        ("Je suis lessivé, la semaine m'a complètement usé.", "La semaine s'est terminée vendredi."),
    ]),
    "others_minds": dimension("Attention to others' inner states", "Relation", [
        ("Je crois qu'il était blessé, même s'il souriait.", "Il souriait pendant le repas."),
        ("Elle avait l'air inquiète pour sa mère, elle n'osait pas en parler.", "Elle a parlé de sa mère au téléphone."),
        ("J'ai senti qu'il se sentait seul depuis le départ de ses enfants.", "Ses enfants sont partis à la rentrée."),
    ], [
        ("Je pense qu'il avait honte de ne pas savoir répondre.", "Il n'a pas répondu à la question."),
        ("Elle cachait sa déception derrière une blague, je l'ai bien vu.", "Elle a fait une blague à la fin de la réunion."),
        ("Il devait se sentir exclu quand nous parlions sans lui.", "Nous avons parlé pendant qu'il était à côté."),
    ]),
}
