-- Pictures of MAME's screen after the frames in MAME_SHOTS (comma list), into the snapshot directory in that order; then it ends.
local want, last, n = {}, 0, 0
for f in os.getenv("MAME_SHOTS"):gmatch("%d+") do want[tonumber(f)] = true; last = math.max(last, tonumber(f)) end
shot = emu.add_machine_frame_notifier(function()
  n = n + 1
  if want[n] then manager.machine.video:snapshot() end
  if n > last then manager.machine:exit() end
end)
