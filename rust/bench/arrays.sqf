// pushBack, apply, select, forEach and sort.
private _n = 0;
for "_round" from 1 to 20 do {
    private _a = [];
    for "_i" from 1 to 5000 do { _a pushBack ((_i * 7919) % 5003) };
    private _b = _a apply { _x * 2 };
    private _c = _b select { _x > 100 };
    _c sort true;
    { _n = _n + 1 } forEach _c;
};
diag_log str _n;
