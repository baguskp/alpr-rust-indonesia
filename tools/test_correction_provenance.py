import sqlite3
from pathlib import Path
import unittest


ROOT = Path(__file__).parents[1]
MIGRATION = ROOT / "backend/migrations/20261220100000_add_correction_provenance.sql"


class CorrectionProvenanceTests(unittest.TestCase):
    def test_one_read_cannot_count_twice_and_passages_are_distinct(self):
        db = sqlite3.connect(":memory:")
        db.executescript(
            """
            CREATE TABLE plate_reads (id INTEGER PRIMARY KEY, plate TEXT NOT NULL);
            CREATE TABLE plate_corrections (
                raw TEXT PRIMARY KEY, corrected TEXT NOT NULL,
                confirmations INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO plate_reads VALUES (1, 'B1234O');
            INSERT INTO plate_reads VALUES (2, 'B1234O');
            """
        )
        db.executescript(MIGRATION.read_text(encoding="utf-8"))

        db.execute(
            """INSERT INTO plate_correction_evidence
               (plate_read_id, passage_id, raw, corrected)
               VALUES (?, ?, ?, ?)
               ON CONFLICT(plate_read_id) DO UPDATE SET
                 passage_id = excluded.passage_id,
                 raw = excluded.raw,
                 corrected = excluded.corrected""",
            (1, "passage-a", "B1234O", "B12340"),
        )
        db.execute(
            """INSERT INTO plate_correction_evidence
               (plate_read_id, passage_id, raw, corrected)
               VALUES (?, ?, ?, ?)
               ON CONFLICT(plate_read_id) DO UPDATE SET
                 passage_id = excluded.passage_id,
                 raw = excluded.raw,
                 corrected = excluded.corrected""",
            (1, "passage-a", "B1234O", "B12340"),
        )
        db.execute(
            """INSERT INTO plate_correction_evidence
               (plate_read_id, passage_id, raw, corrected)
               VALUES (?, ?, ?, ?)""",
            (2, "passage-b", "B1234O", "B12340"),
        )

        count = db.execute(
            """SELECT COUNT(DISTINCT passage_id)
               FROM plate_correction_evidence
               WHERE raw = ? AND corrected = ?""",
            ("B1234O", "B12340"),
        ).fetchone()[0]
        self.assertEqual(count, 2)


if __name__ == "__main__":
    unittest.main()
