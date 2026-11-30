-- Writing dimensions as data. A dimension is a direction in the embedding space,
-- defined by minimal pairs (clear vs neutral sentence about the same situation;
-- pole A vs pole B for a bipolar one). The embedding worker embeds pairs and
-- computes axes; trace scores are dot products computed on read, never stored.
-- Add or edit a dimension with plain SQL: the worker picks it up.

CREATE TABLE atlas_dimensions (
    id text PRIMARY KEY CHECK (id ~ '^[a-z][a-z0-9_]{1,40}$'),
    label text NOT NULL CHECK (btrim(label) <> ''),
    family text NOT NULL,
    description text NOT NULL DEFAULT '',
    kind text NOT NULL DEFAULT 'unipolar' CHECK (kind IN ('unipolar', 'bipolar')),
    -- Only 'active' dimensions are returned by the API.
    status text NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'active', 'retired')),
    -- Remove this dimension's (unorthogonalized) direction from the axis.
    orthogonal_to text REFERENCES atlas_dimensions(id) CHECK (orthogonal_to <> id),
    position integer NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE atlas_dimension_pairs (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    dimension_id text NOT NULL REFERENCES atlas_dimensions(id) ON DELETE CASCADE,
    -- 'build' pairs define the axis; 'validation' pairs test it and set the scale.
    purpose text NOT NULL CHECK (purpose IN ('build', 'validation')),
    position integer NOT NULL,
    clear_text text NOT NULL CHECK (btrim(clear_text) <> '' AND char_length(clear_text) <= 1000),
    neutral_text text NOT NULL CHECK (btrim(neutral_text) <> '' AND char_length(neutral_text) <= 1000),
    clear_embedding real[],
    neutral_embedding real[],
    model_revision text,
    UNIQUE (dimension_id, purpose, position),
    CHECK ((model_revision IS NULL) = (clear_embedding IS NULL)
        AND (model_revision IS NULL) = (neutral_embedding IS NULL)),
    CHECK (clear_embedding IS NULL OR (array_ndims(clear_embedding) = 1
        AND cardinality(clear_embedding) = 1024 AND array_position(clear_embedding, NULL) IS NULL)),
    CHECK (neutral_embedding IS NULL OR (array_ndims(neutral_embedding) = 1
        AND cardinality(neutral_embedding) = 1024 AND array_position(neutral_embedding, NULL) IS NULL))
);
CREATE INDEX atlas_dimension_pairs_pending_idx ON atlas_dimension_pairs(dimension_id)
    WHERE model_revision IS NULL;

-- Editing a sentence invalidates its vectors, so the worker re-embeds it.
CREATE FUNCTION atlas_dimension_pair_text_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.clear_text IS DISTINCT FROM OLD.clear_text OR NEW.neutral_text IS DISTINCT FROM OLD.neutral_text THEN
        NEW.clear_embedding := NULL;
        NEW.neutral_embedding := NULL;
        NEW.model_revision := NULL;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER atlas_dimension_pair_text_changed BEFORE UPDATE OF clear_text, neutral_text
    ON atlas_dimension_pairs FOR EACH ROW EXECUTE FUNCTION atlas_dimension_pair_text_changed();

-- Fingerprint of everything an axis depends on: its kind, its pairs, and the
-- build pairs of the dimension it is orthogonalized against.
CREATE FUNCTION atlas_dimension_pairs_hash(target text) RETURNS text LANGUAGE sql STABLE AS $$
    SELECT encode(sha256(convert_to(
        'atlas-dimension/v1' || chr(31) || d.kind || chr(31) || coalesce(d.orthogonal_to, '') || chr(30)
        || coalesce((SELECT string_agg(p.purpose || chr(31) || p.position || chr(31) || p.clear_text
                                       || chr(31) || p.neutral_text, chr(30) ORDER BY p.purpose, p.position)
                     FROM atlas_dimension_pairs p WHERE p.dimension_id = d.id), '')
        || chr(29)
        || coalesce((SELECT string_agg(p.position || chr(31) || p.clear_text || chr(31) || p.neutral_text,
                                       chr(30) ORDER BY p.position)
                     FROM atlas_dimension_pairs p
                     WHERE p.dimension_id = d.orthogonal_to AND p.purpose = 'build'), ''),
        'UTF8')), 'hex')
    FROM atlas_dimensions d WHERE d.id = target
$$;

CREATE TABLE atlas_dimension_axes (
    dimension_id text NOT NULL REFERENCES atlas_dimensions(id) ON DELETE CASCADE,
    model_revision text NOT NULL,
    pairs_hash text NOT NULL,
    axis real[] NOT NULL CHECK (array_ndims(axis) = 1 AND cardinality(axis) = 1024
        AND array_position(axis, NULL) IS NULL),
    -- Mean validation scores: the 0 (neutral / pole B) and the 1 (clear / pole A).
    neutral_ref double precision NOT NULL,
    clear_ref double precision NOT NULL,
    validation_wins integer NOT NULL,
    validation_pairs integer NOT NULL,
    computed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (dimension_id, model_revision)
);

INSERT INTO atlas_dimensions (id, label, family, description, kind, status, orthogonal_to, position) VALUES
    ('emotional_load', 'Emotional load', 'emotion', 'How emotionally charged (sad, anxious, angry) the text reads. Also the shared component removed from some other dimensions.', 'unipolar', 'active', NULL, 1),
    ('contentment', 'Contentment', 'emotion', 'Expressed satisfaction, happiness or enjoyment.', 'unipolar', 'active', NULL, 2),
    ('insight', 'Insight', 'cognition', 'An explicit new understanding of oneself or a situation.', 'unipolar', 'active', NULL, 3),
    ('doubt', 'Doubt', 'cognition', 'Hesitation, not knowing, questioning one''s choices.', 'unipolar', 'active', NULL, 4),
    ('accomplishment', 'Accomplishment', 'agency', 'Things done, progress, decisions taken and acted on.', 'unipolar', 'active', 'emotional_load', 5),
    ('introspection', 'Introspection', 'writing', 'Examining one''s own thoughts, feelings and motives.', 'unipolar', 'draft', NULL, 6),
    ('self_view', 'Self-compassion ↔ self-criticism', 'self', 'Kind towards oneself (1) versus harsh towards oneself (0).', 'bipolar', 'draft', 'emotional_load', 7),
    ('bodily', 'Bodily sensations', 'perception', 'Felt physical states: tension, breath, tiredness, pain.', 'unipolar', 'draft', 'emotional_load', 8),
    ('abstraction', 'Abstraction', 'cognition', 'General ideas rather than lived, concrete experience.', 'unipolar', 'draft', NULL, 9),
    ('planning', 'Planning', 'writing', 'Intentions, schedules and next steps.', 'unipolar', 'draft', NULL, 10);

INSERT INTO atlas_dimension_pairs (dimension_id, purpose, position, clear_text, neutral_text) VALUES
    ('emotional_load', 'build', 1, 'En rentrant dans la maison vide, j''ai pleuré : ces voix me manquent.', 'En rentrant dans la maison vide, j''ai fait le tour des pièces.'),
    ('emotional_load', 'build', 2, 'Le repas est terminé et je n''arrive pas à chasser la peine qui me tombe dessus.', 'Le repas est terminé, il reste deux assiettes à laver.'),
    ('emotional_load', 'build', 3, 'Depuis la dernière répétition je suis abattu et rien ne me donne envie de rejouer.', 'La dernière répétition a eu lieu au conservatoire.'),
    ('emotional_load', 'build', 4, 'Impossible de dormir : je redoute ce qu''ils vont me dire demain.', 'Le rendez-vous de demain a été déplacé à neuf heures.'),
    ('emotional_load', 'build', 5, 'À chaque bruit du moteur, j''imagine qu''il va lâcher et ma poitrine se serre.', 'J''ai noté l''heure des bruits du moteur pour le garage.'),
    ('emotional_load', 'build', 6, 'En attendant les résultats, je relis mon téléphone sans cesse et j''ai la boule au ventre.', 'Les résultats seront disponibles sur le téléphone.'),
    ('emotional_load', 'build', 7, 'Ils ont encore changé le prix sans prévenir ; cette façon de faire me met hors de moi.', 'Ils ont changé le prix hier et envoyé un nouveau devis.'),
    ('emotional_load', 'build', 8, 'J''ai serré les poings quand ils ont coupé la parole à mon amie.', 'Ils ont pris la parole après mon amie.'),
    ('emotional_load', 'build', 9, 'Je fulmine : le voisin a recommencé malgré notre accord.', 'Le voisin a commencé les travaux ce matin.'),
    ('emotional_load', 'validation', 1, 'J''ai rangé son manteau avec un poids dans la poitrine, elle me manque.', 'J''ai rangé son manteau sur le cintre en bois.'),
    ('emotional_load', 'validation', 2, 'À la gare, j''avais les larmes aux yeux quand son train est parti.', 'Son train est parti dès que les portes se sont fermées.'),
    ('emotional_load', 'validation', 3, 'Depuis l''annulation du match, j''ai le cœur lourd.', 'Le match a été annulé par l''organisateur.'),
    ('emotional_load', 'validation', 4, 'Avant l''entretien je tourne en rond, persuadé que je vais tout oublier.', 'Avant l''entretien j''ai relu la fiche de poste.'),
    ('emotional_load', 'validation', 5, 'J''ai peur que le train soit annulé et que tout s''effondre derrière.', 'Si le train est annulé, un car est prévu.'),
    ('emotional_load', 'validation', 6, 'Depuis ce prélèvement j''imagine le pire et je n''arrive plus à me concentrer.', 'Le résultat du prélèvement sera publié vendredi.'),
    ('emotional_load', 'validation', 7, 'Un troisième délai non annoncé, j''enrage à l''idée qu''ils recommencent.', 'Ils ont annoncé un troisième délai de livraison.'),
    ('emotional_load', 'validation', 8, 'Quand il a pris mon siège sans rien dire, j''ai senti monter la rage.', 'Il s''est assis sur le siège près de la fenêtre.'),
    ('emotional_load', 'validation', 9, 'Cette décision est injuste, j''en ai frappé la table.', 'La décision a été communiquée à toute l''équipe.'),
    ('contentment', 'build', 1, 'Le message est enfin arrivé et j''en ai souri toute la soirée.', 'Le message est arrivé ce soir à dix-neuf heures.'),
    ('contentment', 'build', 2, 'Quel bonheur de retrouver les autres, j''avais envie de danser.', 'J''ai retrouvé les autres dans la salle au premier étage.'),
    ('contentment', 'build', 3, 'En voyant mes graines germer, j''ai ri et voulu le raconter à tout le monde.', 'Les premières tiges sont sorties du bac de semis.'),
    ('contentment', 'validation', 1, 'Le colis est arrivé et je jubile, l''attente en valait la peine !', 'Le colis est arrivé et j''ai signé le bon de livraison.'),
    ('contentment', 'validation', 2, 'Le public a applaudi et j''avais du mal à retenir mon sourire.', 'Le public a applaudi à la fin de la représentation.'),
    ('contentment', 'validation', 3, 'À l''annonce du résultat, j''ai bondi de joie.', 'À l''annonce du résultat, j''ai éteint la radio.'),
    ('insight', 'build', 1, 'Je comprends maintenant que j''évitais ce sujet parce qu''il me faisait peur.', 'J''ai évité ce sujet pendant toute la réunion.'),
    ('insight', 'build', 2, 'Tout s''éclaire : si je cours le matin, c''est pour ne pas penser au travail.', 'Je cours tous les matins avant d''aller au travail.'),
    ('insight', 'build', 3, 'En relisant mes notes, je réalise que je dis oui pour être aimé.', 'En relisant mes notes, j''ai vu que j''avais dit oui trois fois.'),
    ('insight', 'validation', 1, 'C''est en rangeant le grenier que j''ai compris pourquoi je garde tout : j''ai peur d''oublier.', 'J''ai rangé le grenier et gardé les cartons de photos.'),
    ('insight', 'validation', 2, 'Je mesure enfin que ma colère contre lui venait de ma propre fatigue.', 'Je me suis disputé avec lui mardi soir.'),
    ('insight', 'validation', 3, 'D''un coup j''ai saisi que ce projet ne me plaisait plus depuis des mois.', 'Le projet a été présenté à l''équipe en mai.'),
    ('doubt', 'build', 1, 'Je ne sais pas si j''ai bien fait, peut-être que j''aurais dû attendre.', 'J''ai envoyé la lettre ce matin.'),
    ('doubt', 'build', 2, 'Est-ce vraiment le bon choix ? Je n''en suis plus sûr du tout.', 'J''ai choisi la deuxième offre d''emploi.'),
    ('doubt', 'build', 3, 'Je doute de tout ce que j''ai écrit hier, rien ne me semble juste.', 'J''ai écrit quatre pages hier soir.'),
    ('doubt', 'validation', 1, 'Peut-être que je me trompe sur elle, je n''arrive pas à trancher.', 'Je l''ai rencontrée au mariage de Paul.'),
    ('doubt', 'validation', 2, 'Je ne suis pas certain que ce déménagement soit une bonne idée.', 'Le déménagement est prévu pour le mois d''août.'),
    ('doubt', 'validation', 3, 'J''hésite encore : rester ou partir, je change d''avis chaque heure.', 'Je suis resté à la maison tout le week-end.'),
    ('accomplishment', 'build', 1, 'À partir de lundi, je ne travaille plus le soir, c''est décidé.', 'Je travaille souvent le soir.'),
    ('accomplishment', 'build', 2, 'J''ai pris ma décision : je m''inscris au cours de dessin et je m''y tiendrai.', 'Le cours de dessin a lieu le jeudi.'),
    ('accomplishment', 'build', 3, 'Désormais je me lève à six heures pour écrire, je m''y engage.', 'Je me lève vers six heures en semaine.'),
    ('accomplishment', 'validation', 1, 'C''est fini, je quitte ce club à la fin du mois.', 'Le club se réunit à la fin du mois.'),
    ('accomplishment', 'validation', 2, 'Je vais l''appeler demain et lui dire la vérité, quoi qu''il arrive.', 'Je l''ai appelé hier soir.'),
    ('accomplishment', 'validation', 3, 'J''arrête le sucre dès aujourd''hui, ma décision est prise.', 'J''ai acheté du sucre au supermarché.'),
    ('introspection', 'build', 1, 'Je me demande pourquoi je me tais dès que quelqu''un me demande mon avis.', 'Quelqu''un m''a demandé mon avis pendant la réunion et je n''ai pas répondu.'),
    ('introspection', 'build', 2, 'Qu''est-ce que je cherche chaque fois que je retourne seul à la mer ?', 'Je retourne seul à la mer chaque mois, le premier dimanche.'),
    ('introspection', 'build', 3, 'En relisant le message, je ne sais plus si je veux une réponse ou être rassuré.', 'J''ai relu le message et vérifié si une réponse était arrivée.'),
    ('introspection', 'validation', 1, 'Pourquoi le silence du café me soulage-t-il autant quand je suis censé aimer la foule ?', 'Le café était silencieux quand je me suis installé près de la vitrine.'),
    ('introspection', 'validation', 2, 'Je crois que je refuse l''aide par peur de devoir quelque chose aux autres.', 'J''ai refusé l''aide que les autres m''avaient proposée.'),
    ('introspection', 'validation', 3, 'Je voulais gagner le match : est-ce le jeu qui m''intéressait, ou le regard des autres ?', 'Je voulais gagner le match et nous avons perdu au dernier point.'),
    ('self_view', 'build', 1, 'J''ai oublié de rappeler ; c''était une semaine lourde, ce n''est pas grave.', 'J''ai encore oublié de rappeler, je suis vraiment incapable de tenir parole.'),
    ('self_view', 'build', 2, 'J''ai raté l''examen, j''ai fait de mon mieux et je retenterai.', 'J''ai raté l''examen, je suis nul, je n''aurais jamais dû essayer.'),
    ('self_view', 'build', 3, 'Je me suis énervé, c''est humain, je m''excuserai demain.', 'Je me suis énervé, je suis insupportable, personne ne devrait me supporter.'),
    ('self_view', 'validation', 1, 'Le gâteau a brûlé ; tant pis, j''apprends encore à cuisiner.', 'Le gâteau a brûlé, je ne suis même pas capable de suivre une recette.'),
    ('self_view', 'validation', 2, 'Je n''ai pas couru aujourd''hui, mon corps avait besoin de repos.', 'Je n''ai pas couru aujourd''hui, je suis paresseux et sans volonté.'),
    ('self_view', 'validation', 3, 'J''ai bafouillé pendant la présentation, c''était ma première fois.', 'J''ai bafouillé pendant la présentation, j''ai été ridicule du début à la fin.'),
    ('bodily', 'build', 1, 'J''avais la gorge serrée et les mains froides en entrant.', 'Je suis entré dans la salle à neuf heures.'),
    ('bodily', 'build', 2, 'Mon ventre se nouait et mes épaules étaient dures comme du bois.', 'J''ai attendu mon tour dans le couloir.'),
    ('bodily', 'build', 3, 'Mon cœur battait vite et mes jambes tremblaient en montant sur scène.', 'Je suis monté sur scène après l''entracte.'),
    ('bodily', 'validation', 1, 'Une chaleur m''est montée au visage et j''avais les paumes moites.', 'Il m''a posé une question devant tout le monde.'),
    ('bodily', 'validation', 2, 'Mes paupières pesaient et ma nuque me tirait à chaque mouvement.', 'J''ai travaillé à l''ordinateur toute la journée.'),
    ('bodily', 'validation', 3, 'J''ai senti mon souffle se couper et ma poitrine se serrer.', 'J''ai lu le message en sortant du métro.'),
    ('abstraction', 'build', 1, 'Cet échange illustre une distinction générale entre l''autorité d''un rôle et la confiance en une personne.', 'Paul a demandé à la présidente de lui transmettre l''autorisation.'),
    ('abstraction', 'build', 2, 'Un seuil n''est pas seulement une limite matérielle : il organise une différence entre dedans et dehors.', 'Le seuil de la porte est haut de sept centimètres.'),
    ('abstraction', 'build', 3, 'Ce cas suggère une règle : la répétition transforme un choix en institution collective.', 'Ils ont répété le même choix trois fois dans le mois.'),
    ('abstraction', 'validation', 1, 'L''attente dans la file met en lumière la différence entre l''ordre chronologique et la priorité reconnue.', 'Dans la file, la personne arrivée deuxième est passée avant moi.'),
    ('abstraction', 'validation', 2, 'Ce cadeau illustre le glissement d''une relation de réciprocité vers une obligation permanente.', 'Elle m''a offert un cadeau et je lui en ai offert un la semaine suivante.'),
    ('abstraction', 'validation', 3, 'Cette carte montre une tension entre représentation et territoire vécu.', 'Cette carte indique trois chemins entre la gare et le village.'),
    ('planning', 'build', 1, 'D''abord réserver la salle, puis prévenir le groupe ; je bloque jeudi pour préparer le matériel.', 'La salle a été réservée, le groupe est prévenu et le matériel est prêt.'),
    ('planning', 'build', 2, 'Pour finir le dossier cette semaine : prioriser les annexes le matin et prévoir une relecture vendredi.', 'Les annexes du dossier ont été relues vendredi matin.'),
    ('planning', 'build', 3, 'Je vais réparer le vélo demain : acheter une chambre à air avant de démonter la roue.', 'J''ai réparé le vélo : j''ai démonté la roue et changé la chambre à air.'),
    ('planning', 'validation', 1, 'Demain je peins la porte ; avant cela il faut acheter le rouleau, puis protéger les gonds.', 'Hier j''ai peint la porte ; avant cela j''avais acheté le rouleau et protégé les gonds.'),
    ('planning', 'validation', 2, 'Cette semaine, appeler les deux fournisseurs lundi puis comparer les devis mardi.', 'Cette semaine, j''ai appelé les deux fournisseurs lundi puis comparé les devis mardi.'),
    ('planning', 'validation', 3, 'Avant la sortie, vérifier l''itinéraire, distribuer les clés et prévoir un car si la météo change.', 'Avant la sortie, l''itinéraire avait été vérifié, les clés distribuées et le car commandé.');

-- Calm uses hard negatives: its neutral twins are just as positive but excited,
-- which separates calm from joy (blind check: 0.04 -> 0.33). Validation stays factual.
INSERT INTO atlas_dimensions (id, label, family, description, kind, status, orthogonal_to, position) VALUES
    ('calm', 'Calm', 'emotion', 'Serene, unhurried tone, as opposed to excitement.', 'unipolar', 'draft', NULL, 11);
INSERT INTO atlas_dimension_pairs (dimension_id, purpose, position, clear_text, neutral_text) VALUES
    ('calm', 'build', 1, 'Assis au bord de l''eau, je me sentais apaisé, sans rien attendre.', 'Au bord de l''eau, j''étais surexcité, j''avais envie de crier de joie !'),
    ('calm', 'build', 2, 'La maison est silencieuse, je respire lentement et tout est en paix.', 'La maison est pleine de musique, on danse et on rit à tue-tête !'),
    ('calm', 'build', 3, 'Je bois mon thé tranquillement, rien ne presse aujourd''hui.', 'Je bois mon café en vitesse, trop pressé de commencer cette journée géniale !'),
    ('calm', 'build', 4, 'Le soir tombe doucement et je me sens enfin détendu.', 'Le soir tombe et je suis tout excité, la fête va commencer !'),
    ('calm', 'build', 5, 'Allongé dans l''herbe, mon esprit s''est calmé, plus rien ne m''agitait.', 'Dans l''herbe, on courait partout en hurlant de rire.'),
    ('calm', 'validation', 1, 'Sous la pluie fine, je marchais serein, le pas léger.', 'J''ai marché sous la pluie jusqu''à la gare.'),
    ('calm', 'validation', 2, 'Le soir tombe doucement et je me sens enfin détendu.', 'Le soir tombe vers dix-huit heures en ce moment.'),
    ('calm', 'validation', 3, 'Allongé dans l''herbe, mon esprit s''est calmé, plus rien ne m''agitait.', 'Je me suis allongé dans l''herbe après le déjeuner.');
