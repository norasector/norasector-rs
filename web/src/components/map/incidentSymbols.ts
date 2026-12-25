// Share the same paths between Leaflet markers and the layer key.
export const incidentSymbols = {
  medical: { label: 'Medical', fill: '#b7e6ff', d: 'M9 2h6v7h7v6h-7v7H9v-7H2V9h7Z' },
  fire: { label: 'Fire / alarm', fill: '#ffcb76', d: 'M12 2 23 21H1Z' },
  priority: { label: 'Serious', fill: '#ff887b', d: 'M12 1 23 12 12 23 1 12Z' },
  other: { label: 'Other', fill: '#f1f5f8', d: 'M4 4h16v16H4Z' },
};
