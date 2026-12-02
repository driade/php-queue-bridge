<?php

namespace App\Jobs;

final class EsquemaMiniatura implements \Illuminate\Contracts\Queue\ShouldQueue
{
    public function __construct(private int $imagenId) {}
}
