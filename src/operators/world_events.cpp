#include "world_events.h"
#include "ops_events.h"
#include "object.h"
#include "d_object.h"
#include "../runtime/value.h"
#include "../runtime/runtime.h"
#include "../runtime/d_array.h"

#include <memory>
#include <string>
#include <vector>

using namespace sqf::runtime;
using namespace sqf::types;

namespace
{
    const std::string each_frame_context_name = "EachFrame";

    value object_target(const std::shared_ptr<object>& target)
    {
        return value(std::make_shared<d_object>(target));
    }

    void append(std::vector<sqf::operators::pending_handler>& to, std::vector<sqf::operators::pending_handler> from)
    {
        to.insert(to.end(), from.begin(), from.end());
    }

    std::vector<sqf::operators::pending_handler> mission_handlers(runtime& runtime, std::string_view event, const std::vector<value>& params)
    {
        return sqf::operators::registered_handlers(runtime, "mission", {}, event, value(std::make_shared<d_array>(params)));
    }

    /// The object's handlers for the event, then its MP handlers for the matching MP event. SQF-VM is one
    /// machine, so MPKilled runs exactly where Killed does.
    std::vector<sqf::operators::pending_handler> object_handlers(runtime& runtime, const std::shared_ptr<object>& target,
        std::string_view event, const std::vector<value>& params)
    {
        auto target_value = object_target(target);
        auto params_value = value(std::make_shared<d_array>(params));
        auto pending = sqf::operators::registered_handlers(runtime, "basic", target_value, event, params_value);
        append(pending, sqf::operators::registered_handlers(runtime, "mp", target_value, "MP" + std::string(event), params_value));
        return pending;
    }
}

void sqf::operators::fire_object_event(::sqf::runtime::runtime& runtime, const std::shared_ptr<::sqf::types::object>& target,
    std::string_view event, std::vector<::sqf::runtime::value> params)
{
    run_handlers(runtime, runtime.context_active(), object_handlers(runtime, target, event, params));
}

void sqf::operators::fire_object_and_mission_event(::sqf::runtime::runtime& runtime, const std::shared_ptr<::sqf::types::object>& target,
    std::string_view object_event, std::vector<::sqf::runtime::value> object_params,
    std::string_view mission_event, std::vector<::sqf::runtime::value> mission_params,
    std::function<void()> after)
{
    auto pending = object_handlers(runtime, target, object_event, object_params);
    auto mission = mission_handlers(runtime, mission_event, mission_params);
    pending.insert(pending.end(), mission.begin(), mission.end());
    run_handlers(runtime, runtime.context_active(), pending, std::move(after));
}

void sqf::operators::fire_mission_event(::sqf::runtime::runtime& runtime, std::string_view event, std::vector<::sqf::runtime::value> params, bool deferred)
{
    auto pending = mission_handlers(runtime, event, params);
    if (pending.empty())
    {
        return;
    }
    if (deferred)
    {
        auto handler_context = runtime.context_create().lock();
        handler_context->name(std::string(event));
        run_handlers(runtime, *handler_context, pending);
        return;
    }
    run_handlers(runtime, runtime.context_active(), pending);
}

void sqf::operators::ops_world_events(::sqf::runtime::runtime& runtime)
{
    // EachFrame handlers run in their own unscheduled script once per pass over all scripts. They only
    // run while another script is running, so SQF-VM still ends when the tested scripts are done.
    runtime.add_frame_callback([](::sqf::runtime::runtime& runtime)
    {
        auto pending = mission_handlers(runtime, "EachFrame", {});
        if (pending.empty())
        {
            return;
        }
        bool other_scripts = false;
        for (auto it = runtime.context_begin(); it != runtime.context_end(); ++it)
        {
            if ((*it)->name() != each_frame_context_name && !(*it)->empty())
            {
                other_scripts = true;
                break;
            }
        }
        if (!other_scripts)
        {
            return;
        }
        auto frame_context = runtime.context_create().lock();
        frame_context->name(each_frame_context_name);
        run_handlers(runtime, *frame_context, pending);
    });
}
