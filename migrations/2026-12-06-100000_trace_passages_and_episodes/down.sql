DROP TRIGGER atlas_episodes_forget_descriptions ON users;
DROP FUNCTION atlas_episodes_forget_descriptions();
DROP TABLE atlas_episodes;
DROP TABLE atlas_episode_state;
DROP TABLE trace_passages;
DROP FUNCTION atlas_episodes_passages_removed();
DROP FUNCTION atlas_episodes_passages_added();
DROP TRIGGER trace_passages_forget_replaced ON trace_embeddings;
DROP FUNCTION trace_passages_forget_replaced();
