-- Manual query plan inspection. Run these to decide where to add indexes.
-- Not automated — execute by hand against a populated DB.

-- ── SQLite ────────────────────────────────────────────────────────────────────
-- Run with: sqlite3 gsmarena.db

EXPLAIN QUERY PLAN
SELECT * FROM phones WHERE brand_id = 'samsung-phones-9';

EXPLAIN QUERY PLAN
SELECT * FROM phone_details pd
JOIN phones p ON pd.phone_id = p.id
WHERE p.brand_id = 'samsung-phones-9';

EXPLAIN QUERY PLAN
SELECT MIN(fetched_at) FROM phones WHERE brand_id = 'samsung-phones-9';

-- If you see "SCAN phones" instead of "SEARCH phones USING INDEX", add:
-- CREATE INDEX idx_phones_brand_id ON phones(brand_id);
-- CREATE INDEX idx_phones_brand_year ON phones(brand_id, announced_year DESC);

-- ── PostgreSQL ────────────────────────────────────────────────────────────────
-- Run with: psql $DATABASE_URL

EXPLAIN ANALYZE
SELECT * FROM phones WHERE brand_id = 'samsung-phones-9';

EXPLAIN ANALYZE SELECT * FROM phone_details pd
JOIN phones p ON pd.phone_id = p.id
WHERE p.brand_id = 'samsung-phones-9';

EXPLAIN ANALYZE
SELECT MIN(fetched_at) FROM phones WHERE brand_id = 'samsung-phones-9';

-- If you see "Seq Scan" instead of "Index Scan", add:
-- CREATE INDEX idx_phones_brand_id ON phones(brand_id);
-- CREATE INDEX idx_phones_brand_year ON phones(brand_id, announced_year DESC NULLS LAST);
-- ANALYZE phones; -- update planner statistics after bulk insert
