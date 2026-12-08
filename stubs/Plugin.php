<?php

namespace {NAMESPACE};

use Filament\Contracts\Plugin;
use Filament\Panel;

class {PLUGIN} implements Plugin
{
    public function getId(): string
    {
        return '{PACKAGE}';
    }

    public function register(Panel $panel): void
    {
    }

    public function boot(Panel $panel): void
    {
    }

    public static function make(): static
    {
        return app(static::class);
    }

    public static function get(): static
    {
        return filament(app(static::class)->getId());
    }
}
