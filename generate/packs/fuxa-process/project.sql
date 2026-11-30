-- Run sqlite3 NEW_PROJECT_DB ".read project.sql" from the generated set.
-- This is a native FUXA 1.3.6 project database. Existing projects are refused.
.bail on
BEGIN IMMEDIATE;
CREATE TABLE general(name TEXT PRIMARY KEY, value TEXT);
CREATE TABLE views(name TEXT PRIMARY KEY, value TEXT);
CREATE TABLE devices(name TEXT PRIMARY KEY, value TEXT, connection TEXT, cntid TEXT, cntpwd TEXT);
CREATE TABLE scripts(name TEXT PRIMARY KEY, value TEXT);
CREATE TEMP VIEW site AS SELECT CAST(readfile('site.json') AS TEXT) AS doc;
CREATE TEMP VIEW areas AS
 WITH manifest(path) AS (
   SELECT entry.value ->> 'path' FROM json_each(CAST(readfile('generated-set.json') AS TEXT), '$.files') AS entry
 ), pages(path, directory) AS (
   SELECT path, substr(path, 1, length(path) - length('/area.json')) FROM manifest WHERE path GLOB '*/area.json'
 )
 SELECT directory AS id, CAST(readfile(path) AS TEXT) AS model,
        CAST(readfile(directory || '/area.svg') AS TEXT) AS svg FROM pages;
CREATE TEMP VIEW signals AS
 SELECT 't_' || (s.value ->> 'key') AS id, s.value AS signal
 FROM site, json_each(site.doc, '$.signals') AS s
 WHERE s.value ->> 'publication_path' IS NOT NULL;
-- FUXA reads only a message's top-level keys, and a reading's value and time may sit deeper
-- (the signed map's field, e.g. readable.value): each tag takes the whole message and the read
-- script (field.js) returns the field the map names, one JSON level per dot.
CREATE TEMP VIEW tags AS
 SELECT id, json_object('id',id,'name',signal ->> 'name','type','raw',
 'address',(doc ->> '$.wire.root') || '/' || (signal ->> 'publication_path') || '/' || (doc ->> '$.wire.suffix'),
 'scaleReadFunction','readField',
 'scaleReadParams','[{"name":"path","type":"value","value":' || json_quote(doc ->> '$.wire.field') || '}]') AS tag FROM signals,site
 UNION ALL
 SELECT 'stamp_' || (signal ->> 'key'), json_object('id','stamp_' || (signal ->> 'key'),
 'name',(signal ->> 'name') || ' source time','type','raw',
 'address',(doc ->> '$.wire.root') || '/' || (signal ->> 'publication_path') || '/' || (doc ->> '$.wire.suffix'),
 'scaleReadFunction','readField',
 'scaleReadParams','[{"name":"path","type":"value","value":' || json_quote(doc ->> '$.wire.timestamp') || '}]') FROM signals,site;
INSERT INTO devices(name,value)
 SELECT 'd_site', json_object('id','d_site','name','Site readings','type','MQTTclient',
 'enabled',json('true'),'polling',500,'property',json_object('address',CASE doc ->> '$.wire.tls' WHEN 'false' THEN 'mqtt://' ELSE 'mqtts://' END || (doc ->> '$.wire.host') || ':' || (doc ->> '$.wire.port')),
 'tags',json((SELECT json_group_object(id,json(tag)) FROM tags))) FROM site;
-- The scheduled script writes exclusively to local display tags on FUXA's own server.
CREATE TEMP VIEW display_tags AS
 SELECT 'age_' || (s.value ->> 'key') AS id,'string' AS type,'Awaiting reading' AS init FROM site,json_each(doc,'$.signals') s
 UNION ALL SELECT 'dim_' || (s.value ->> 'key'),'number',1 FROM site,json_each(doc,'$.signals') s
 UNION ALL SELECT 'dim_' || (m.value ->> 'xid'),'number',1 FROM site,json_each(doc,'$.machines') m;
INSERT INTO devices(name,value) SELECT 'server',json_object('id','0','name','FUXA Server','type','FuxaServer',
 'property',json('{}'),'tags',json_group_object(id,json_object('id',id,'name',id,'type',type,'init',init))) FROM display_tags;
INSERT INTO scripts(name,value) VALUES('readField',json_object('id','readField','name','readField',
 'parameters',json('[{"name":"value","type":"value"},{"name":"path","type":"value"}]'),'mode','SERVER','sync',json('true'),
 'code',CAST(readfile('field.js') AS TEXT)));
INSERT INTO scripts(name,value) VALUES('displayAge',json_object('id','displayAge','name','displayAge',
 'parameters',json('[]'),'mode','SERVER','scheduling',json_object('mode','interval','interval',1),
 'code',CAST(readfile('freshness.js') AS TEXT)));
CREATE TEMP VIEW captions AS SELECT key AS path,value AS caption FROM site,json_each(doc,'$.names');
CREATE TEMP VIEW pages AS
 SELECT a.*, coalesce(c.caption, model ->> 'id') AS caption
 FROM areas AS a LEFT JOIN captions AS c ON c.path = (a.model ->> 'id');
CREATE TEMP VIEW readouts AS
 SELECT a.id AS page, s.value AS signal,
        coalesce(s.value ->> 'measure', s.value ->> 'leaf') AS meaning,
        coalesce(s.value ->> 'ucum', s.value ->> 'unit') AS unit,
        site.doc -> 'reading_format' AS fmt
 FROM pages AS a, json_each(a.model,'$.machines') AS m,
      json_each(m.value,'$.signals') AS s, site;
CREATE TEMP VIEW gauges AS
 SELECT page, 'VAL_' || (signal ->> 'key') AS id,
 json_object('id','VAL_' || (signal ->> 'key'),'type','svg-ext-value','label','Value',
 'name',signal ->> 'name','property',json_object('variableId','t_' || (signal ->> 'key'),
 'ranges',json_array(json_object('type','unit','fractionDigits',
 CASE WHEN signal ->> 'encoding' != 'bool' THEN CAST(coalesce(
   (SELECT value FROM json_each(fmt, '$.by_meaning') WHERE key = readouts.meaning),
   (SELECT value FROM json_each(fmt, '$.by_unit') WHERE key = readouts.unit),
   fmt ->> 'default_digits') AS TEXT) END)))) AS gauge
 FROM readouts WHERE signal ->> 'show_value'
 UNION ALL
 SELECT page, side.prefix || (signal ->> 'key'),
 json_object('id',side.prefix || (signal ->> 'key'),'type','svg-ext-gauge_semaphore',
 'property',json_object('variableId','t_' || (signal ->> 'key'),'ranges',json_array(
 json_object('min',0,'max',0,'color',side.zero),json_object('min',1,'max',1,'color',side.one))))
 FROM readouts CROSS JOIN (SELECT 'OFF_' AS prefix,'#17333c' AS zero,'none' AS one
 UNION ALL SELECT 'ON_','none','#17333c') AS side WHERE signal ->> 'has_state_words'
 UNION ALL
 SELECT page,'LVL_' || (signal ->> 'key'),
 json_object('id','LVL_' || (signal ->> 'key'),'type','svg-ext-gauge_progress',
 'property',json_object('variableId','t_' || (signal ->> 'key'),'ranges',json_array(
 json_object('min',signal ->> 'low','max',signal ->> 'high','color','#528c9c'))))
 FROM readouts WHERE signal ->> 'draws_fill'
 UNION ALL SELECT page,'AGE_' || (signal ->> 'key'),json_object('id','AGE_' || (signal ->> 'key'),
 'type','svg-ext-value','property',json_object('variableId','age_' || (signal ->> 'key'))) FROM readouts
 UNION ALL SELECT page,'DIM_' || id,json_object('id','DIM_' || id,'type','svg-ext-gauge_semaphore',
 'property',json_object('variableId','dim_' || id,'ranges',json_array(
 json_object('min',0,'max',0,'color','none'),json_object('min',1,'max',1,'color','rgba(242,246,245,0.55)'))))
 FROM (SELECT page,signal ->> 'key' AS id FROM readouts
 UNION ALL SELECT p.id,m.value ->> 'xid' FROM pages p,json_each(p.model,'$.machines') m);
-- Resolve display names before serializing the complete SVG into FUXA's view.
-- Model labels enter XML text nodes, so escape their markup characters here.
CREATE TEMP VIEW drawings AS
 WITH RECURSIVE labels(page,idx,svg) AS (
   SELECT id,0,svg FROM pages
   UNION ALL
   SELECT l.page,l.idx+1,
     replace(l.svg,'<tspan id="caption-' || (m.value ->> 'xid') || '"/>',
       replace(replace(replace(coalesce(c.caption,m.value ->> 'name'),'&','&amp;'),'<','&lt;'),'>','&gt;'))
   FROM labels l JOIN pages p ON p.id=l.page JOIN json_each(p.model,'$.machines') m ON m.key=l.idx
   LEFT JOIN captions c ON c.path=(m.value ->> 'id')
 )
 SELECT p.id,l.svg,max(820,(SELECT max(m.value ->> 'x')+220 FROM json_each(p.model,'$.machines') m)) AS width,
 max(340,(SELECT max((m.value ->> 'y')+155+40*json_array_length(m.value,'$.signals')) FROM json_each(p.model,'$.machines') m)) AS height
 FROM labels l JOIN pages p ON p.id=l.page WHERE l.idx=json_array_length(p.model,'$.machines');
INSERT INTO views(name,value)
 SELECT p.id,json_object('id',p.id,'name',p.caption,'type','svg',
 'profile',json_object('width',d.width,
 'height',d.height,'bkcolor','#f2f6f5'),'items',json((SELECT json_group_object(id,json(gauge)) FROM gauges WHERE page=p.id)),
 'variables',json('{}'),'svgcontent',replace(d.svg,'width="PAGE_WIDTH" height="PAGE_HEIGHT" viewBox="0 0 PAGE_WIDTH PAGE_HEIGHT"',
   printf('width="%d" height="%d" viewBox="0 0 %d %d"',d.width,d.height,d.width,d.height))) FROM pages AS p JOIN drawings d ON p.id=d.id;
INSERT INTO general(name,value)
 SELECT 'layout',json_object('autoresize',json('true'),'zoom','autoresize','start',(SELECT id FROM pages ORDER BY length(model ->> 'id'),id LIMIT 1),
 'navigation',json_object('mode','over','type','inline','bkcolor','#e5eeee','fgcolor','#19333d','items',json_group_array(json_object('view',id,'text',caption,'icon','dashboard'))),
 'showdev',json('false'),'header',json_object('items',json_array())) FROM (SELECT * FROM pages ORDER BY caption,id);
INSERT INTO general(name,value) SELECT 'name',json_quote(coalesce((SELECT caption FROM captions WHERE path=(doc ->> '$.site.id')),doc ->> '$.site.name')) FROM site;
COMMIT;

