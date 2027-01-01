pm.sendRequest({
  url: pm.environment.get('baseUrl') + '/token',
  method: 'POST',
}, (error, response) => {
  pm.environment.set('token', response.json().access_token);
  pm.request.headers.upsert({ key: 'Authorization', value: 'Bearer ' + response.json().access_token });
});
