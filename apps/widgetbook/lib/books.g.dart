// Generated from docs/journeys/books.json. Do not edit.
part of 'books_preview.dart';

const booksComponent = 'Books';

enum BooksScenario {
  open('Open a storybook'),
  search('Choose from the list'),
  restart('Change chapter while it reads'),
  audio('Chapters with audio'),
  fullScreen('Full screen'),
  rendering('Look around while it renders');

  const BooksScenario(this.title);

  final String title;
}
