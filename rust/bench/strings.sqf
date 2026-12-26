// format, find, splitString and hash map access.
private _map = createHashMap;
for "_i" from 1 to 50000 do {
    private _key = format ["key_%1", _i];
    _map set [_key, count (_key splitString "_")];
};
private _hits = 0;
{ if (_x find "key_1" == 0) then { _hits = _hits + 1 } } forEach (keys _map);
diag_log str [count _map, _hits];
