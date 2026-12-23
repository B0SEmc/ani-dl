-- Loaded by mpv: writes "position duration" regularly so ani-dl can resume.
local path = os.getenv("ANIDL_POSITION_FILE")
local position, duration

mp.observe_property("time-pos", "number", function(_, value)
    if value then position = value end
end)
mp.observe_property("duration", "number", function(_, value)
    if value then duration = value end
end)

local function save()
    if not (path and position) then return end
    local file = io.open(path, "w")
    if file then
        file:write(string.format("%.3f %.3f\n", position, duration or 0))
        file:close()
    end
end

mp.add_periodic_timer(5, save)
mp.register_event("shutdown", save)
