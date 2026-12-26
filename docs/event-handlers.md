# Event handlers in sqf-vm

sqf-vm implements the Arma event-handler registration, removal, inspection, and
legacy setter commands. SQF-VM raises a few events itself (below). Any handler can also be fired by hand with the VM-only
`triggerEvent__` command.

Supported trigger forms:

```sqf
triggerEvent__ ["mission", "EachFrame", []];
triggerEvent__ ["music", "MusicStart", ["TrackClass", 0, 0, 120]];
triggerEvent__ ["3den", "OnUndo", []];
triggerEvent__ ["object", _unit, "Killed", [_unit, _killer]];
triggerEvent__ ["group", _group, "CombatModeChanged", [_group, "COMBAT"]];
triggerEvent__ ["mp", _unit, "MPKilled", [_unit, _killer]];
triggerEvent__ ["control", _control, "ButtonClick", [_control]];
triggerEvent__ ["display", _display, "KeyDown", [_display, 1]];
triggerEvent__ ["editor", _mapControl, "SelectObject", [_object]];
triggerEvent__ ["inGameUI", "Action", _arguments];
triggerEvent__ ["userAction", "ReloadMagazine", "Activate", [true]];
triggerEvent__ ["publicVariable", "VariableName", ["VariableName", _value, objNull]];
triggerEvent__ ["legacy", "onEachFrame", []];
```

For a target-specific public-variable handler, use
`["publicVariable", _target, "VariableName", _arguments]`.

Handlers receive `_this`, `_thisEvent`, and `_thisEventHandler`. Mission handlers
registered with an optional third argument also receive `_thisArgs`. Handler IDs
are stable after individual removal; current Arma behavior for ID preservation or
reset after the various remove-all commands is mirrored.

Control and Display command overloads are registered, but the current runtime
does not yet provide concrete Control or Display values. 

## Events raised by SQF-VM

| Command in the script | Events |
| --- | --- |
| `setDamage` that kills | `Killed`, `MPKilled`, mission `EntityKilled` |
| `deleteVehicle` | `Deleted`, mission `EntityDeleted`; the object's handlers are then removed |
| Creating an object | mission `EntityCreated` |
| Crew changes (`moveIn*`, `moveOut`) | `GetIn`, `GetInMan`, `GetOut`, `GetOutMan` |
| Each pass over the scheduled scripts | mission `EachFrame` |

Handlers run unscheduled. No other event fires by itself.
