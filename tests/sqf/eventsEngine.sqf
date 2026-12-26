[
    ["assertEqual", { sqfvm_test_mp = 0; private _car = createVehicle ["Car", [0, 0, 0], [], 0, "CAN_COLLIDE"]; _car addMPEventHandler ["MPKilled", { sqfvm_test_mp = sqfvm_test_mp + 1 }]; _car setDamage 1; sqfvm_test_mp }, 1],
    ["assertEqual", { private _car = createVehicle ["Car", [0, 0, 0], [], 0, "CAN_COLLIDE"]; private _id = _car addEventHandler ["Killed", {}]; _car getEventHandlerInfo ["Killed", _id] }, [true, true, 1]],
    ["assertEqual", { sqfvm_test_info = []; private _car = createVehicle ["Car", [0, 0, 0], [], 0, "CAN_COLLIDE"]; _car addEventHandler ["Killed", { sqfvm_test_info = [_thisEvent, _thisEventHandler] }]; _car setDamage 1; sqfvm_test_info }, ["Killed", 0]],
    ["assertEqual", { sqfvm_test_args = []; private _id = addMissionEventHandler ["EntityKilled", { sqfvm_test_args = _thisArgs }, [5]]; private _car = createVehicle ["Car", [0, 0, 0], [], 0, "CAN_COLLIDE"]; _car setDamage 1; removeMissionEventHandler ["EntityKilled", _id]; sqfvm_test_args }, [5]],
    ["assertEqual", { sqfvm_test_suspend = true; addMissionEventHandler ["SQFVM_Unscheduled", { sqfvm_test_suspend = canSuspend }]; triggerEvent__ ["mission", "SQFVM_Unscheduled", []]; [sqfvm_test_suspend, canSuspend] }, [false, true]]
]
