-- Switchboard: loads the plugin for C-w h, j, k and l past Neovim's edge
-- windows that the server running this pane wrote, named by
-- $SWITCHBOARD_NVIM_DATA. Written into Neovim's own data directory, which a
-- plugin manager resetting the runtimepath (lazy.nvim's default) keeps; it
-- does nothing outside Switchboard or with Settings' nvim_pane_edges off.
local dir = vim.env.SWITCHBOARD_NVIM_DATA or ''
if dir == '' or (vim.env.SWITCHBOARD or '') == '' then
  return
end
local plugin = dir .. '/nvim/site/plugin/switchboard.lua'
if vim.fn.filereadable(plugin) == 1 then
  vim.cmd('source ' .. vim.fn.fnameescape(plugin))
end
