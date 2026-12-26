[
    ["assertEqual", { [1, 2, 3] select [1] }, [2, 3]],
    ["assertEqual", { [1, 2, 3] select [3] }, []],
    ["assertEqual", { [1, 2, 3] select [0, 2] }, [1, 2]],
    ["assertEqual", { call (compileScript ["compileScript.inc.sqf"]) }, 3],
    ["assertEqual", { call (compileScript ["compileScript.inc.sqf", false, "private _base = 10; "]) }, 13],
    ["assertTrue",  { isFinal (compileScript ["compileScript.inc.sqf", true]) }],
    ["assertFalse", { isFinal (compileScript ["compileScript.inc.sqf"]) }],
    ["assertTrue",  { isNull configOf objNull }],
    ["assertTrue",  { isNull configOf (createVehicle ["Car", [0, 0, 0], [], 0, "CAN_COLLIDE"]) }],
    ["assertEqual", { configparse__ "class CfgVehicles { class SqfvmTestCar { }; };"; configName configOf (createVehicle ["SqfvmTestCar", [0, 0, 0], [], 0, "CAN_COLLIDE"]) }, "SqfvmTestCar"],
    ["assertEqual", { __GAME_VER_MAJ__ }, 2]
]
