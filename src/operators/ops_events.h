#pragma once

#include "../runtime/value.h"
#include "../runtime/instruction_set.h"

#include <functional>
#include <string>
#include <string_view>
#include <vector>

namespace sqf::runtime
{
    class runtime;
    class context;
}

namespace sqf::operators
{
    /// A handler that is about to run, with the magic variables it gets.
    struct pending_handler
    {
        ::sqf::runtime::instruction_set code;
        ::sqf::runtime::value params;
        std::string event;
        size_t id;
        ::sqf::runtime::value arguments;
    };

    /// The handlers registered for an event, in the order they were added. family is "basic" (add*EventHandler),
    /// "mp" (addMPEventHandler) or "mission"; target is the object or group, and is ignored for "mission".
    std::vector<pending_handler> registered_handlers(::sqf::runtime::runtime& runtime, const std::string& family,
        ::sqf::runtime::value::cref target, std::string_view event, ::sqf::runtime::value params);

    /// Removes the object's handlers, so a later object cannot inherit them.
    void forget_event_target(::sqf::runtime::runtime& runtime, ::sqf::runtime::value::cref target);

    /// Pushes the handlers onto the script so they run one after another, first added first, unscheduled.
    /// `after` runs once the last handler is done, or at once when there is none.
    void run_handlers(::sqf::runtime::runtime& runtime, ::sqf::runtime::context& target,
        std::vector<pending_handler> handlers, std::function<void()> after = {});

    /// The event handler commands. triggerEvent__ fires any registered event by hand; the events SQF-VM
    /// raises itself are in world_events.
    void ops_events(::sqf::runtime::runtime& runtime);
}
