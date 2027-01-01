---
title: Proxy du système, script PAC et authentification
description: Envoyer ses requêtes par le proxy du système, un proxy saisi ou un script PAC, et s’y authentifier en Basic, Digest, NTLM ou Kerberos.
---
# Proxy

IamApi emploie le proxy de votre système : il n’y a souvent rien à régler. Pour en changer, ouvrez **Réglages → Proxy**.

::: warning Pas essayé sur un vrai réseau d’entreprise
Les proxys du système, les scripts PAC, la détection automatique et la connexion Windows à un proxy sont essayés sur un domaine Windows de test, pas encore sur un vrai réseau d’entreprise. Si le vôtre échoue, [dites-le-nous](https://github.com/OmniboxCreator/iamapi-desktop/issues) avec des noms fictifs.
:::

| **Passer par** | Ce que cela fait |
|---|---|
| **Le proxy du système** | Les variables `http_proxy`, `https_proxy`, `all_proxy` et `no_proxy` si elles existent. Sinon, sous Windows, les réglages Internet, avec leur script et la détection automatique. Sous Linux, seulement ces variables : le proxy des réglages du bureau n’est pas lu |
| **Aucun proxy** | Connexion directe, même si le système a un proxy |
| **Saisi à la main** | HTTP, HTTPS, SOCKS4 ou SOCKS5, avec un compte au besoin |
| **Un script** | Un fichier PAC, par son adresse ou son chemin |

La **Chronologie** d’une réponse dit quel proxy a servi et ce qui l’a choisi.

## S’identifier auprès du proxy

Basic, Digest, NTLM et Negotiate (Kerberos) sont pris en charge pour les proxys HTTP. Avec NTLM ou Negotiate, laissez le nom et le mot de passe vides pour employer la session ouverte sur ce poste (pour NTLM, sous Windows seulement). Le mot de passe va au [coffre](/fr/vault/vault).

## Exceptions

Avec **Saisi à la main**, donnez dans **Exceptions** les serveurs à joindre sans le proxy, séparés par des virgules : `*.interne.example, 10.0.*`. Un domaine vaut aussi pour ses sous-domaines, et `:8443` à la fin limite l’exception à un port.

`localhost` et les autres adresses de votre poste se joignent toujours directement, sauf si le proxy est lui aussi sur votre poste. Un proxy d’analyse placé sur votre propre poste peut donc servir, une fois saisi à la main.

## Un script (PAC)

Si le proxy que choisit votre script demande la session ouverte sur ce poste, IamApi vous la demande d’abord, une fois par proxy et par collection. Celui des réglages de Windows la reçoit sans question, comme dans un navigateur.

Une adresse se relit toutes les 30 minutes, un fichier à chaque envoi. Le script ne voit jamais le chemin d’une adresse `https`. S’il est injoignable, la requête part sans proxy, et la réponse le dit.

## Le proxy d’une collection

Une collection peut avoir son proxy, le même pour toute l’équipe. Faites un clic droit sur la collection dans l’arbre, choisissez **Modifier**, ouvrez **Réglages**, et mettez **Proxy** sur **Le sien**. Il passe avant celui des réglages d’IamApi, et s’écrit dans `opencollection.yml` :

<<< @/examples/network/proxy.yml

Ce proxy voit les serveurs que vous contactez et, en `http`, tout ce que vous envoyez. Rien ne part donc avant que vous choisissiez **Accepter ce proxy**. L’accord vaut pour cet hôte et ce port. Il est retenu pour cette collection sur ce poste, et vous pouvez [le retirer](/fr/vault/servers#revoir-et-retirer) à tout moment.

**Aucun proxy** impose une connexion directe (`disabled: true` dans le fichier). Pour Digest, NTLM ou Negotiate, écrivez la méthode devant le nom : `digest:ada`, `ntlm:DOMAINE\ada`, ou `negotiate:` seul pour la session ouverte.
