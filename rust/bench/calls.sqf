// Function calls with params, and scope lookup.
fnc_add = { params ["_a", "_b"]; _a + _b };
private _total = 0;
for "_i" from 1 to 200000 do { _total = [_total, 1] call fnc_add };
diag_log str _total;
