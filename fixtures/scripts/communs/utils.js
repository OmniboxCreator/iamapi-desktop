const formatDate = (date) => {
  return new Date(date).toISOString();
};

const bearer = (cle) => {
  return `Bearer ${cle}`;
};

module.exports = {
  formatDate,
  bearer,
};
