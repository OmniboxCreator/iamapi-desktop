bru.visualize('table', {
  name: 'Customers',
  provider: 'ag-grid',
  props: {
    columnDefinitions: [
      { field: 'name', headerName: 'Name' },
      { field: 'email', headerName: 'Email' },
    ],
    rowData: res.body.items,
  },
})
