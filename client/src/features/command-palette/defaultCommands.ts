import { Command } from './types';
import { commandRegistry } from './CommandRegistry';
import {
  Settings,
  HelpCircle,
  RefreshCw,
  Download,
  Upload,
  Maximize2,
  Eye,
  RotateCcw,
  Save,
  Terminal,
} from 'lucide-react';
import { useSettingsStore } from '../../store/settingsStore';
import { useControlCenterUI } from '../control-center/state/useControlCenterUI';
import { REGISTRY } from '../control-center/registry/settingsRegistry';

// Register default categories
export function registerDefaultCategories() {
  commandRegistry.registerCategory({
    id: 'navigation',
    name: 'Navigation',
    priority: 1
  });

  commandRegistry.registerCategory({
    id: 'settings',
    name: 'Settings',
    icon: Settings,
    priority: 2
  });

  commandRegistry.registerCategory({
    id: 'view',
    name: 'View',
    icon: Eye,
    priority: 3
  });

  commandRegistry.registerCategory({
    id: 'help',
    name: 'Help',
    icon: HelpCircle,
    priority: 4
  });

  commandRegistry.registerCategory({
    id: 'system',
    name: 'System',
    icon: Terminal,
    priority: 5
  });
}

/**
 * Every command here must do something the user can see (defaultCommands.test.ts).
 * `shortcut` is only a badge: the palette binds nothing but Ctrl/Cmd+K, so give one
 * only to a key that is bound elsewhere.
 */
export function registerDefaultCommands() {
  const commands: Command[] = [
    {
      id: 'nav.settings',
      title: 'Open Settings',
      description: 'Open the settings panel',
      category: 'navigation',
      icon: Settings,
      keywords: ['preferences', 'config', 'configuration'],
      handler: () => {
        const ui = useControlCenterUI.getState();
        // The section last open, or the first one.
        ui.openGroup(ui.activeGroup ?? REGISTRY[0].id);
      }
    },
    {
      id: 'nav.help',
      title: 'Show Help',
      description: 'Show the keyboard shortcuts',
      category: 'navigation',
      icon: HelpCircle,
      keywords: ['docs', 'documentation', 'guide'],
      handler: () => {
        window.dispatchEvent(new CustomEvent('show-keyboard-shortcuts'));
      }
    },
    {
      id: 'help.keyboard',
      title: 'Show Keyboard Shortcuts',
      description: 'Display all available keyboard shortcuts',
      category: 'help',
      icon: Terminal,
      shortcut: { key: '?', shift: true },
      keywords: ['hotkeys', 'bindings', 'keys'],
      handler: () => {
        window.dispatchEvent(new CustomEvent('show-keyboard-shortcuts'));
      }
    },
    {
      id: 'settings.reset',
      title: 'Reset All Settings',
      description: 'Reset all settings to default values',
      category: 'settings',
      icon: RotateCcw,
      keywords: ['default', 'restore'],
      handler: async () => {
        const confirmed = window.confirm('Are you sure you want to reset all settings to default?');
        if (confirmed) {
          try {
            await useSettingsStore.getState().resetSettings();
            window.location.reload();
          } catch (error) {
            alert(`Settings not reset: ${error instanceof Error ? error.message : 'the server did not answer'}`);
          }
        }
      }
    },
    {
      id: 'settings.export',
      title: 'Export Settings',
      description: 'Export current settings to a file',
      category: 'settings',
      icon: Download,
      keywords: ['save', 'backup'],
      handler: async () => {
        const settingsJson = await useSettingsStore.getState().exportSettings();
        const blob = new Blob([settingsJson], { type: 'application/json' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = `settings-${new Date().toISOString().split('T')[0]}.json`;
        a.click();
        URL.revokeObjectURL(url);
      }
    },
    {
      id: 'settings.import',
      title: 'Import Settings',
      description: 'Import settings from a file',
      category: 'settings',
      icon: Upload,
      keywords: ['load', 'restore'],
      handler: async () => {
        const input = document.createElement('input');
        input.type = 'file';
        input.accept = '.json';
        input.onchange = async (e) => {
          const file = (e.target as HTMLInputElement).files?.[0];
          if (file) {
            const text = await file.text();
            try {
              await useSettingsStore.getState().importSettings(text);
              window.location.reload();
            } catch (error) {
              alert(`Import not finished: ${error instanceof Error ? error.message : 'check the file format'}`);
            }
          }
        };
        input.click();
      }
    },
    {
      id: 'view.fullscreen',
      title: 'Toggle Fullscreen',
      description: 'Enter or exit fullscreen mode',
      category: 'view',
      icon: Maximize2,
      keywords: ['maximize', 'full'],
      handler: () => {
        if (!document.fullscreenElement) {
          document.documentElement.requestFullscreen();
        } else {
          document.exitFullscreen();
        }
      }
    },
    {
      id: 'system.reload',
      title: 'Reload Application',
      description: 'Reload the entire application',
      category: 'system',
      icon: RefreshCw,
      keywords: ['restart'],
      handler: () => {
        window.location.reload();
      }
    },
    {
      id: 'system.save',
      title: 'Save All Changes',
      description: 'Save all pending changes',
      category: 'system',
      icon: Save,
      handler: async () => {
        await useSettingsStore.getState().flushPendingUpdates();
      }
    }
  ];

  commandRegistry.registerCommands(commands);
}

// Initialize default commands and categories
export function initializeCommandPalette() {
  registerDefaultCategories();
  registerDefaultCommands();
}
