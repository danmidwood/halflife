-- The whole schema described in docs/design.md.
--
-- Every user-owned table carries user_id, and child tables reach their
-- parents through composite foreign keys that include it. A product can then
-- only contain substances belonging to the same user, a variant only name
-- substances its own product contains, and so on: the database enforces
-- ownership, rather than every query having to remember to.

CREATE TABLE users (
    id            uuid PRIMARY KEY,
    oidc_issuer   text NOT NULL,
    oidc_subject  text NOT NULL,
    display_name  text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    UNIQUE (oidc_issuer, oidc_subject)
);

-- Only a SHA-256 of each session token is stored, so a leaked database (or
-- backup) holds nothing that can be replayed as a cookie.
CREATE TABLE sessions (
    token_hash  bytea PRIMARY KEY,
    user_id     uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    created_at  timestamptz NOT NULL DEFAULT now(),
    expires_at  timestamptz NOT NULL
);
CREATE INDEX sessions_expires_at ON sessions (expires_at);

-- An OIDC sign-in in progress: the state handed to the provider, and the
-- PKCE verifier and nonce needed when it comes back. Rows live for minutes.
CREATE TABLE oidc_logins (
    csrf_state     text PRIMARY KEY,
    pkce_verifier  text NOT NULL,
    nonce          text NOT NULL,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE substances (
    id                 uuid PRIMARY KEY,
    user_id            uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    name               text NOT NULL CHECK (name <> ''),
    color              text NOT NULL CHECK (color ~ '^#[0-9a-f]{6}$'),
    -- Display only. Every amount is stored in milligrams.
    display_unit       text NOT NULL CHECK (display_unit IN ('ug', 'mg', 'g')),
    -- How the substance clears. Each model has its own parameter columns,
    -- required by the CHECK below when that model is chosen; adding a model
    -- means adding its value, its columns and its clause.
    elimination_model  text NOT NULL CHECK (elimination_model IN ('first_order')),
    half_life_minutes  double precision CHECK (half_life_minutes > 0),
    vd_l_per_kg        double precision NOT NULL CHECK (vd_l_per_kg > 0),
    ec50_ng_per_ml     double precision NOT NULL CHECK (ec50_ng_per_ml > 0),
    hill_coefficient   double precision NOT NULL DEFAULT 1 CHECK (hill_coefficient > 0),
    archived_at        timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, user_id),
    CHECK (elimination_model <> 'first_order' OR half_life_minutes IS NOT NULL)
);

CREATE TABLE products (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    name         text NOT NULL CHECK (name <> ''),
    archived_at  timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, user_id)
);

-- How one substance gets in from one product. Kinetics live here rather than
-- on the product because two substances in the same capsule need not absorb
-- alike.
CREATE TABLE product_components (
    product_id          uuid NOT NULL,
    substance_id        uuid NOT NULL,
    user_id             uuid NOT NULL,
    -- zero_order: enters at a constant rate for absorption_minutes.
    -- first_order: absorbed at a tapering rate, peaking at absorption_minutes.
    absorption_model    text NOT NULL CHECK (absorption_model IN ('zero_order', 'first_order')),
    absorption_minutes  double precision NOT NULL CHECK (absorption_minutes > 0),
    bioavailability     double precision NOT NULL CHECK (bioavailability > 0 AND bioavailability <= 1),
    PRIMARY KEY (product_id, substance_id),
    FOREIGN KEY (product_id, user_id) REFERENCES products (id, user_id) ON DELETE CASCADE,
    FOREIGN KEY (substance_id, user_id) REFERENCES substances (id, user_id)
);

-- A choice offered in the dose sheet: "2 mg", "Double", "1 capsule".
CREATE TABLE variants (
    id           uuid PRIMARY KEY,
    product_id   uuid NOT NULL REFERENCES products ON DELETE CASCADE,
    name         text NOT NULL CHECK (name <> ''),
    sort_order   integer NOT NULL DEFAULT 0,
    archived_at  timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, product_id)
);

-- How much of each of its product's substances a variant contains. The
-- second foreign key is what limits it to substances the product has.
CREATE TABLE variant_amounts (
    variant_id    uuid NOT NULL,
    product_id    uuid NOT NULL,
    substance_id  uuid NOT NULL,
    amount_mg     double precision NOT NULL CHECK (amount_mg > 0),
    PRIMARY KEY (variant_id, substance_id),
    FOREIGN KEY (variant_id, product_id) REFERENCES variants (id, product_id) ON DELETE CASCADE,
    FOREIGN KEY (product_id, substance_id) REFERENCES product_components (product_id, substance_id)
);

-- The id is generated by the client when the dose is logged, which is what
-- makes replaying a queued write safe.
CREATE TABLE doses (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    product_id   uuid NOT NULL,
    variant_id   uuid NOT NULL,
    taken_at     timestamptz NOT NULL,
    received_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, product_id),
    FOREIGN KEY (product_id, user_id) REFERENCES products (id, user_id),
    FOREIGN KEY (variant_id, product_id) REFERENCES variants (id, product_id)
);
CREATE INDEX doses_user_taken_at ON doses (user_id, taken_at DESC);

-- Amounts are copied from the variant at logging time: what was taken is a
-- fact, and correcting a product's recipe later must not rewrite it.
-- Kinetics are deliberately not copied; see docs/design.md.
CREATE TABLE dose_amounts (
    dose_id       uuid NOT NULL,
    product_id    uuid NOT NULL,
    substance_id  uuid NOT NULL,
    amount_mg     double precision NOT NULL CHECK (amount_mg > 0),
    PRIMARY KEY (dose_id, substance_id),
    FOREIGN KEY (dose_id, product_id) REFERENCES doses (id, product_id) ON DELETE CASCADE,
    FOREIGN KEY (product_id, substance_id) REFERENCES product_components (product_id, substance_id)
);
CREATE INDEX dose_amounts_substance ON dose_amounts (substance_id);

-- Interpolated linearly between measurements; see docs/design.md.
CREATE TABLE body_weights (
    id           uuid PRIMARY KEY,
    user_id      uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    measured_at  timestamptz NOT NULL,
    kg           double precision NOT NULL CHECK (kg > 0),
    UNIQUE (user_id, measured_at)
);
