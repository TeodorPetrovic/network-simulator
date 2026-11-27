# Word to PDF converter for build.mjs.
FROM alpine:3.21
RUN apk add --no-cache libreoffice-writer font-carlito font-dejavu font-liberation openjdk17-jre-headless
