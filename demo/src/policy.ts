export function classify(error: unknown, command: 'greet' | 'version'): string {
  if (command === 'greet' && error === 'locale_denied') return 'Locale denied';
  if (typeof error !== 'string') return 'IPC error';
  const acl = error === 'Command ' + command + ' not allowed by ACL'
    || error.startsWith(command + ' not allowed on window ');
  return acl ? 'ACL denied' : 'IPC error';
}
