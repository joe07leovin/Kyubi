CREATE TABLE equipment_keys(site_key TEXT PRIMARY KEY, tag TEXT UNIQUE);
INSERT INTO equipment_keys VALUES ('site-line-7','2'),('site-equipment-51','tank');
CREATE TABLE signal_keys(site_key TEXT PRIMARY KEY, tag TEXT UNIQUE);
INSERT INTO signal_keys VALUES ('site-signal-91','temperature'),('site-signal-92','unconfirmed');
CREATE TABLE part_keys(site_key TEXT PRIMARY KEY, tag TEXT UNIQUE);
INSERT INTO part_keys VALUES ('site-membership-30','tank');
