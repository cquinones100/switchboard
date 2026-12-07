-- Switchboard: C-w h, j, k and l at the edge of Neovim's windows move to the
-- Switchboard pane beside it. The workspace's server writes this file into
-- its own state directory and puts it on the runtimepath of Neovim started
-- in its panes; Settings' nvim_pane_edges turns it off.
-- vim.keymap needs Neovim 0.7 or later; an older one starts as it did.
if vim.g.loaded_switchboard_edges or (vim.env.SWITCHBOARD or '') == ''
  or vim.fn.has('nvim-0.7') == 0 then
  return
end
vim.g.loaded_switchboard_edges = true

-- nvim-data/nvim/site/plugin/switchboard.lua: the running server's binary is
-- named in nvim-data/bin, read at each press, so an editor left open across
-- an upgrade reaches the new server's.
local here = debug.getinfo(1, 'S').source:sub(2)
local bin_file = vim.fn.fnamemodify(here, ':p:h:h:h:h') .. '/bin'
local flags = { h = '-L', j = '-D', k = '-U', l = '-R' }

local function move(dir)
  local before = vim.api.nvim_get_current_win()
  vim.cmd(vim.v.count1 .. 'wincmd ' .. dir)
  if vim.api.nvim_get_current_win() ~= before then
    return
  end
  local ok, lines = pcall(vim.fn.readfile, bin_file)
  if not ok or not lines[1] or lines[1] == '' then
    return
  end
  local args = { lines[1], 'select-pane', flags[dir] }
  local pane = vim.env.SWITCHBOARD_PANE or ''
  if pane ~= '' then
    table.insert(args, '-t')
    table.insert(args, pane)
  end
  pcall(vim.fn.jobstart, args)
end

for dir, _ in pairs(flags) do
  -- Normal and Visual mode, as Neovim's own C-w takes both. Your own init is
  -- read before a plugin/ file: a mapping of yours, of these keys or of C-w
  -- itself, stays.
  for _, mode in ipairs({ 'n', 'x' }) do
    if vim.fn.maparg('<C-w>', mode) == '' then
      for _, lhs in ipairs({ '<C-w>' .. dir, '<C-w><C-' .. dir .. '>' }) do
        if vim.fn.maparg(lhs, mode) == '' then
          vim.keymap.set(mode, lhs, function()
            move(dir)
          end, { silent = true, desc = 'Switchboard: window or pane ' .. flags[dir] })
        end
      end
    end
  end
end
