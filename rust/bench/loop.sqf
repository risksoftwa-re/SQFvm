// Arithmetic and variable access in a for loop.
private _sum = 0;
for "_i" from 1 to 1000000 do { _sum = _sum + (_i % 7) };
diag_log str _sum;
