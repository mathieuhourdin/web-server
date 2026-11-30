DELETE FROM atlas_dimensions WHERE id IN ('valence', 'sadness', 'anxiety', 'anger', 'pride', 'shame', 'guilt', 'loneliness', 'hope', 'nostalgia', 'relief', 'enthusiasm', 'affection', 'boredom', 'meaning', 'humor', 'self_worth', 'self_care', 'decision', 'list_notes', 'audience', 'dialogue', 'abstract_ideas', 'romance', 'family', 'friends_social', 'work', 'sport', 'food', 'travel_nature', 'health', 'money', 'politics', 'tech', 'sleep');
UPDATE atlas_dimensions SET status = 'draft' WHERE status = 'exploratory';
ALTER TABLE atlas_dimensions DROP COLUMN display, DROP COLUMN tags;
ALTER TABLE atlas_dimensions DROP CONSTRAINT atlas_dimensions_status_check;
ALTER TABLE atlas_dimensions ADD CONSTRAINT atlas_dimensions_status_check
    CHECK (status IN ('draft', 'active', 'retired'));
