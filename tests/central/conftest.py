"""Fixtures for the central-server tests. They need PostgreSQL: set BITMESH_TEST_DB_URL, or run the tests through
`tools/with-postgres.sh` (see docs/reference/operations.md). These tests are required, so a missing database is a failure."""
import os
import uuid

import pytest
from sqlalchemy import create_engine, text


@pytest.fixture(scope="session")
def db_url() -> str:
    url = os.environ.get("BITMESH_TEST_DB_URL")
    if not url:
        pytest.fail("BITMESH_TEST_DB_URL is not set; run `tools/with-postgres.sh python -m pytest tests` (see operations.md)")
    return url


@pytest.fixture
def db(db_url):
    """An engine whose connections use a fresh schema holding every central table; dropped afterwards."""
    from central.records import schema

    name = "t_" + uuid.uuid4().hex[:12]
    admin = create_engine(db_url, isolation_level="AUTOCOMMIT")
    with admin.connect() as c:
        c.execute(text(f'CREATE SCHEMA "{name}"'))
    engine = create_engine(db_url, connect_args={"options": f"-csearch_path={name}"}, pool_size=8)
    schema.metadata.create_all(engine)
    try:
        yield engine
    finally:
        engine.dispose()
        with admin.connect() as c:
            c.execute(text(f'DROP SCHEMA "{name}" CASCADE'))
        admin.dispose()
