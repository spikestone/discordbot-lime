-- Temporary voice channels are triggered by a dedicated voice channel: when a
-- member joins it, the bot spawns a private temp channel for that member and
-- deletes it again once it empties. The trigger channel is stored as a
-- nullable column so existing rows stay valid; NULL means "not configured".
ALTER TABLE voice_channel_config ADD COLUMN trigger_channel_id INTEGER;