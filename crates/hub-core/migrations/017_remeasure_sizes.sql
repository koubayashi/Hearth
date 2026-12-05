-- Sizes were saved per game, not per folder: a game whose folder Hearth
-- corrected (Valorant to Riot's, folder games out of Binaries) kept the old
-- folder's size. Installed games are measured again; games on drives that
-- aren't connected keep their last size for Storage.
UPDATE games SET install_size = NULL
 WHERE id IN (SELECT game_id FROM store_entries WHERE installed = 1);
